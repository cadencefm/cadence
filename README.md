# Cadence

**A native music workstation for composing, shaping and performing connected musical ideas.**

Let a pad hold a chord while an arpeggio picks out its notes. Edit the chord and both parts follow. Change the arp rate for a single chorus and the pad keeps playing as written.

[Play Meridian in the interactive score](https://cadence.fm/spec/arrangement-space-figure.html) · [Take the Quick Tour](docs/guide/01-quick-tour.md) · [Read the guide at cadence.fm](https://cadence.fm)

![Afterglow in the Score, Material Rack and Output monitor](docs/screenshots/01-arrange.png)

## Why Cadence

**Patch the music.** Place a phrase on the **Score** and draw its notes in the **Material Rack**. Borrow a rhythm from another part or let several instruments follow the same harmony. Follow any phrase back through the stages that made it.

**Patch the sound.** Follow the phrase to its **Sound Rack**. Connect oscillators, samples, envelopes, filters and resonators. Start with a playable instrument and open it up to see how it works.

**Keep your hands on the instrument.** Point at a note, a mixer strip or a cable. Keep your other hand near `W A S D`. Sketch a melody with [Phrase Bloom](docs/guide/02-patterns-and-algebra.md#write-a-phrase-by-ear). Press `Esc` to leave Bloom, point at the bass strip in the Mixer and tap `W` to mute it. Your melody stays selected.

**Play the arrangement.** Launch another pattern over a running song. Change the harmony or ride a filter. Record a take and [keep a passage you like](docs/guide/07-performing-and-takes.md#keep-the-live-lead-in-meridian) in the Score.

[How live coding, trackers, modular synths and games shaped Cadence](docs/why-cadence.md)

## Quick Start

> **Upgrading?** Cadence v0.3.6 uses project format 3. Keep a backup and the original build for older projects and takes, including files from experimental builds. See [project compatibility](docs/guide/01-quick-tour.md#project-compatibility).

Install stable Rust, Git and [Git LFS](https://git-lfs.com/). Linux also needs Vulkan and ALSA development headers (`libasound2-dev` and `pkg-config` on Debian or Ubuntu). macOS uses Metal, Core Audio and Core MIDI.

```sh
git clone https://github.com/cadencefm/cadence.git
cd cadence
git lfs install --local
git lfs pull
cargo run --release
```

With no arguments, Cadence opens **Material Sketch**. Press `Space`. At bar five, listen for the opening melody to start moving across the stereo field. [Try changing both passages with one edit](docs/guide/01-quick-tour.md#change-both-phrases).

To open **Afterglow**, pictured above, run `cargo run --release -- --project examples/afterglow/project.json`. For a blank song use `cargo run --release -- --empty`. Use `--silent` to explore without an audio device.

### Included Examples

| Song | What to try |
|---|---|
| [Meridian](examples/meridian/README.md) | Follow one chord into two instruments. Keep the higher lead for three bars. |
| [Afterglow](examples/afterglow/README.md) | Find the missing half of the hook, then hear it open up in the Drop. |
| [Shared Ground](examples/shared-ground/README.md) | Follow a pickup into the Chorus. Which chord does it belong to? |
| [Midnight Pulse](examples/midnight-pulse/project.json) | Compare the returning sections and ride the Acid Sweep macro. |
| [Iron Circuit](examples/iron-circuit/README.md) | Hear the 303 cut through two drum machines. Follow the filter and drive as the line opens up. |
| [Glass Cathedral](examples/glass-cathedral/README.md) | Listen to seven steps against eleven and change the space around the marimba. |
| [Drum Machines](examples/drum-machines/README.md) | Pick out the sounds of three synth kits in the final groove. |
| [Fivefold Live](examples/fivefold-live/README.md) | Replay a take and listen for a harmony change and its undo. |
| [Signal Garden](examples/material-lab/README.md) | Move one harmony point and hear what changes in the lead and bass. |

## What's Inside

- **Composition and arrangement.** [Write notes and rhythms](docs/guide/02-patterns-and-algebra.md), combine phrases, vary one visit to a section or change meter mid-song. Pin two views side by side to see what a transformation did.
- **Instruments and samples.** [Patch a synth or slice a recording](docs/guide/03-instruments-and-assets.md). Build a kit with velocity layers and choke groups, or [edit a 909 kick](docs/guide/03-instruments-and-assets.md#make-your-own-909-kit) and compare the live synth with a sampled version.
- **Mixing and modulation.** [Trace the signal](docs/guide/04-mixing-fx-and-routing.md) through a 32-bit float mixer with nested buses, sends, sidechain ducking and delay compensation. [Bind a macro](docs/guide/05-macros-and-modulation.md) to several controls or make an accent travel with a phrase.
- **Recording and performance.** [Record audio, connect MIDI or try a virtual controller](docs/guide/06-devices-audio-and-midi.md). [Launch parts together](docs/guide/07-performing-and-takes.md) on a beat, bar or pattern boundary and replay the take.
- **Scripting.** [Build a song from an empty project](examples/agent-session/README.md), render stems or control a running editor over a local socket.

## Visual Tour

Explore *Afterglow*, *Iron Circuit* and *Fivefold Live* through different views of the same music.

| Interactive Signal Graph (`G` → `E` → `2` · *Iron Circuit*) | 32-Bit Float Mixer Console (`4` · *Afterglow*) |
| --- | --- |
| ![Iron Circuit Interactive Signal Graph](docs/screenshots/02-signal-graph.png) | ![Afterglow 32-bit float Mixer Console](docs/screenshots/03-mixer.png) |

| Eurorack Quick Panel (`3` · *Afterglow*) | Eurorack Patchbay & `z-1` Feedback (`3` · *Iron Circuit*) |
| --- | --- |
| ![Afterglow Eurorack Quick Panel](docs/screenshots/05-rack-panel.png) | ![Iron Circuit Eurorack Patchbay](docs/screenshots/11-rack-patchbay.png) |

| `TR-808` 2D Zones Map (`3` · *Iron Circuit*) | Project Macros Deck (`G` → `E` → `1` · *Iron Circuit*) |
| --- | --- |
| ![Iron Circuit TR-808 2D Zones Map](docs/screenshots/04-rack-zones.png) | ![Iron Circuit Project Macros Deck](docs/screenshots/07-macros-deck.png) |

<details>
<summary>More screenshots (11 more views: Sample Waveform &amp; Slicer Deck, Preset Browser, Filter PCF, Pattern Sub-Step Edit Roll, Action Palette, Audio &amp; MIDI Devices, Jam HUD, Take Deck, Light &amp; Neon themes)</summary>

**Sample / Waveform & Slicer Deck (`5` · *Afterglow*)**

![Afterglow Sample Waveform and Slicer Deck](docs/screenshots/18-sample-deck.png)

| Preset Browser (*Iron Circuit*) | Rhythmic `Filter` & Response Curve (*Iron Circuit*) |
| --- | --- |
| ![Iron Circuit Preset Browser](docs/screenshots/14-preset-browser.png) | ![Iron Circuit Rhythmic Filter](docs/screenshots/06-fx-filter-pcf.png) |

| Pattern Sub-Step Roll (*Afterglow*) | Fuzzy Action Palette (`` ` `` / `Cmd/Ctrl+K` · *Afterglow*) |
| --- | --- |
| ![Afterglow Pattern Sub-Step Edit Roll](docs/screenshots/08-pattern-substeps.png) | ![Afterglow Fuzzy Action Palette](docs/screenshots/16-action-palette.png) |

| `Devices · Audio` Interface & Input Meters (`G` → `E` → `4`) | `Devices · MIDI` Controller & RGB Pads (`G` → `E` → `4`) |
| --- | --- |
| ![Afterglow Devices Audio Tab](docs/screenshots/12-devices-audio.png) | ![Afterglow Devices MIDI Tab](docs/screenshots/13-devices-midi.png) |

| Jam Mode HUD & Bank Launchpad (`Cmd/Ctrl+J` · *Afterglow*) | Armed Take Deck & Visual Range (`G` → `E` → `3` · *Fivefold Live*) |
| --- | --- |
| ![Afterglow Jam Mode HUD](docs/screenshots/09-jam-perform.png) | ![Fivefold Live Take Deck](docs/screenshots/15-take-deck.png) |

| `Studio Light` Theme (`Cmd/Ctrl+,` · *Afterglow*) | Settings & `Midnight Neon` Theme (`Cmd/Ctrl+,` · *Afterglow*) |
| --- | --- |
| ![Afterglow Studio Light Theme](docs/screenshots/10-studio-light.png) | ![Afterglow Settings in Midnight Neon](docs/screenshots/17-settings-neon.png) |

</details>

---

## Essential Controls

Press **`?`** in Studio or Jam for the tabbed, `/` searchable reference (or see the full [Lenses & Interaction Spec](docs/spec/lenses-and-interaction.md)).

| Input | Action |
| --- | --- |
| `1` · `2` · `3` · `4` · `5` in Studio (menus and Bloom closed) | Score · Material Rack · Sound Rack · Mixer · Sample |
| `G` → `W` · `Esc` | Open Bank for launch slots and reusable material · go back |
| `Drag` · `Shift+Drag` · `Alt+Click` | Drag dials, faders, notes, gate handles, clips, and curves · `0.1×` fine precision · reset / release live value |
| `Right-Click` / `Q` · `G` · `T` · `V` · `Z` | Open the Context, Go, Transport, View and Layout menus |
| `` ` `` or `Cmd/Ctrl+K` | Fuzzy Action Palette |
| `R` · `D` · `X` · `W` · `S` · `A` · `0` | Point at an object, then rename, duplicate, delete, mute/bypass, solo, audition or reset where available |
| `Double-click` lane · `+ Lane` · `+ Stage` | Create a phrase, a lane with an instrument, or a new stage |
| `C` or **Bloom** on editable Notes | Enter a melody by intervals with Phrase Bloom · `Esc` to leave |
| `Space` · `Home` · `\` | Play/pause · stop · toggle loop |
| `Middle-Click` on the Score, a take or an Orbit | Play from there |
| `Shift+Space` | Pause and fade everything that’s sounding, including notes you started by hand |
| `M` · `R` in Devices → MIDI | MIDI Learn · rescan MIDI ports |
| Action Palette → **Toggle MIDI Note + CC Recording** | Arm or disarm MIDI recording |
| `Cmd/Ctrl+J` · `Alt+1..0` / `Alt+q..p` | Jam Mode · live performance |

---

## Headless CLI, Remote Control & MCP

Use `target/release/cadence` in place of `cadence` below if the binary is outside your path. For a headless CLI without the default audio, MIDI, GUI or ReBirth features, build with `cargo build --release --no-default-features`. The following examples assume the default build.

```sh
# Validate score integrity, mixed-meter length, control warnings, and sample readiness
cadence --project examples/afterglow/project.json --check

# Render deterministic 48 kHz WAV + telemetry report, or parallel per-channel stems
cadence --project examples/afterglow/project.json --render afterglow.wav --render-report report.json
cadence --project examples/afterglow/project.json --stems afterglow-stems/

# Clean-room import a ReBirth RB-338 .rbs song
cadence --import song.rbs --output song.cadence.json

# Launch GUI with --ctl socket and control/inspect it from another terminal
cadence --project examples/iron-circuit/project.json --ctl
cadence ctl state --compact
cadence ctl action '{"op":"set_tempo","bpm":134.0}' --compact
cadence ctl keys 4 Space
cadence ctl screenshot --out /tmp/cadence.png
cadence ctl listen --bars 17..25 --solo "Acid 303,808 Kit" --out /tmp/acid-check.wav

# Or bridge any MCP client onto the running --ctl session over stdio JSON-RPC 2.0
cadence mcp
```

See [CLI, Scripting & Remote Control](docs/guide/08-cli-scripting-and-live-ctl.md) and [Protocols & Persistence](docs/spec/protocols.md) for full details.

---

## Documentation & Contributing

- **User Guide ([cadence.fm](https://cadence.fm)):** [Overview](docs/guide/README.md) · [Quick Tour](docs/guide/01-quick-tour.md) · [Score and Material Rack](docs/guide/02-patterns-and-algebra.md) · [Sound Rack and samples](docs/guide/03-instruments-and-assets.md) · [Mixing, FX & Routing](docs/guide/04-mixing-fx-and-routing.md) · [Modulation and live values](docs/guide/05-macros-and-modulation.md) · [Audio & MIDI](docs/guide/06-devices-audio-and-midi.md) · [Live Performance & Takes](docs/guide/07-performing-and-takes.md) · [CLI & `--ctl`](docs/guide/08-cli-scripting-and-live-ctl.md)
- **Quality goal** · Help make Cadence a production-grade instrument. [Test what must stay stable and assess what should improve](docs/verification.md#regression-testing-and-quality-assessment).
- **Architecture & Specs:** [ARCHITECTURE.md](ARCHITECTURE.md) · [Arrangement Space](docs/spec/arrangement-space.md) · [Material & Timing](docs/spec/material-and-timing.md) · [DSP & Audio Engine](docs/spec/dsp-and-audio-engine.md) · [Lenses & Interaction](docs/spec/lenses-and-interaction.md) · [Design System](docs/spec/design-system.md) · [Protocols](docs/spec/protocols.md)
- **Development:** [CONTRIBUTING.md](CONTRIBUTING.md) · [Verification & Testing](docs/verification.md) · [Issues & Roadmap](https://github.com/cadencefm/cadence/issues) · [MIT License](LICENSE)
