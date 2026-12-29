# Cadence

**Write a phrase, turn it into several parts and play those parts together.**

[Play Meridian in the interactive score](spec/arrangement-space-figure.html). Listen for a pad holding a chord while an arpeggio picks out the notes. Pause at bar five and follow either part back to the chord they share. At bar eleven, a live performance takes the lead up an octave.

![Afterglow in Score, Material Rack and Output](screenshots/01-arrange.png)

In the editor, pick a phrase on the **Score**. Follow the notes through the **Material Rack** to see how the phrase was made. Open the **Sound Rack** to patch the instrument playing it. Keep both racks on screen and change either as you listen.

One hand points, the other stays near `W A S D`. [Try it in the Quick Tour](guide/01-quick-tour.md) or read [why Cadence works this way](why-cadence.md).

## Quick Start

> **Before upgrading**, check [project compatibility](guide/01-quick-tour.md#project-compatibility). Cadence v0.3.5 uses project format 3.

Install stable Rust, Git and [Git LFS](https://git-lfs.com/) for the factory audio. On Linux, install Vulkan support and the ALSA development tools (`libasound2-dev` and `pkg-config` on Debian or Ubuntu).

```sh
git clone https://github.com/cadencefm/cadence.git
cd cadence
git lfs install --local
git lfs pull
cargo run --release
```

This opens **Material Sketch**. Press `Space`. The melody you hear at the start comes back at bar five, moving with the harmony. [Change one note in both passages](guide/01-quick-tour.md#change-both-phrases). Use `cargo run --release -- --silent` to explore without an audio device.

### Choose another starting point

To open **Afterglow**, pictured above, run `cargo run --release -- --project examples/afterglow/project.json`. To start a [new groove](guide/01-quick-tour.md#make-a-groove), run `cargo run --release -- --empty`. The [song guide](guide/#songs-worth-exploring) lists more projects to open in File Hub.

## Try an idea

- [Write a melody by ear](guide/02-patterns-and-algebra.md#write-a-phrase-by-ear). Enter five notes with Phrase Bloom and turn them into a pickup.
- [Make your own 909 kit](guide/03-instruments-and-assets.md#make-your-own-909-kit). Shorten the kick until there’s room for the bass. Compare the live synth and sampler playing the same groove.
- [Solo the drums with their echo](guide/04-mixing-fx-and-routing.md#solo-a-group-with-one-effect). Add the Echo return to a drum solo, then leave just the repeats.
- [Move a filter accent with a phrase](guide/05-macros-and-modulation.md#choose-what-the-control-follows). Decide which changes belong to the notes and which belong to the bar.
- [Keep the live lead in Meridian](guide/07-performing-and-takes.md#keep-the-live-lead-in-meridian). Bring three bars of the performance back into the written song.

## Go further

The [User Guide](guide/) covers the editor, MIDI, recording, export and [remote control](guide/08-cli-scripting-and-live-ctl.md). The [architecture](https://github.com/cadencefm/cadence/blob/main/ARCHITECTURE.md), [specifications](spec/arrangement-space.md) and [verification guide](verification.md) describe how to build and test the instrument.
