# Cadence

**Cadence is a native music workstation for writing, reshaping and performing linked musical ideas.**

Let a pad hold a chord while an arp picks out its notes. Edit the chord and both parts follow. Change the arp rate for a single chorus and the pad keeps playing as written. The **Score** shows where each part plays, the **Material Rack** shows how the phrase is built, and the **Sound Rack** lets you shape the instrument.

> Documentation & user guide: **[cadence.fm](https://cadence.fm)** (built directly from `docs/`).

![Afterglow in Score, Material Rack and 32-bit float Output](docs/screenshots/01-arrange.png)

---

## Why Cadence

- **For DAW producers** *(Ableton, Logic, FL Studio, Bitwig)* — Arrangement timeline with mixed-meter `BarMap` rulers, reusable sections, quantized lane launching, 24-bit audio recording into project samplers, a 32-bit float mixer with nested group routing, sends, lane-triggered sidechain ducking, project macros, and studio effects — all keyboard-first with zero plugin maze.
- **For hardware & modular musicians** *(Eurorack, Elektron, 808/909/303, trackers)* — A unified Eurorack Modular Rack with patchable audio/CV modules, bipolar attenuverters, 1-sample feedback, multi-zone drum kits with choke groups and per-note `Control` locks, rhythmic filter grooves, and 1-key MIDI Learn with controller OLED/LED feedback.
- **For live coders** *(Strudel, TidalCycles, Sonic Pi)* — Composable retained node derivations, live variations, interactive fractional sub-step timing, mixed meters, and deterministic randomness — sculpted directly from the keyboard without writing code on stage.

---

## Quick Start

> **Upgrading?** Cadence v0.3.4 uses project format 3. Keep a backup and the original build for older projects and takes, including files from experimental builds. See [project compatibility](docs/guide/01-quick-tour.md#project-compatibility).

Install stable Rust, Git and [Git LFS](https://git-lfs.com/). Linux also needs Vulkan and ALSA development headers (`libasound2-dev` and `pkg-config` on Debian or Ubuntu). macOS uses Metal, Core Audio and Core MIDI.

```sh
git clone https://github.com/cadencefm/cadence.git
cd cadence
git lfs install --local
git lfs pull
cargo run --release
```

With no arguments, Cadence opens **Material Sketch**. Press `Space` to play. Try the [Quick Tour](docs/guide/01-quick-tour.md) to follow a phrase to its instrument or launch another part from Bank (`G` → `W`).

To open **Afterglow**, pictured above, run `cargo run --release -- --project examples/demo/project.json`. For a blank song use `cargo run --release -- --empty`. The factory audio in the showcases requires the Git LFS files.

### Included Showcases

| Showcase | Style & Length | Highlights |
| --- | --- | --- |
| [**Meridian**](examples/meridian/README.md) | 16 bars · 124 / 128 BPM | [Explore the interactive score](https://cadence.fm/spec/arrangement-space-figure.html), trace two uses of a shared chord and keep a live octave change. |
| [**Afterglow**](examples/demo/README.md) | 64 bars · 128 BPM · Modern EDM | Shared harmony driving supersaws, leads, arps, and bass; reusable sections; multi-lane `EDM Kit` with per-note `Control` locks; automated `FX Sweep`; 6 Macros; 5 sidechain ducks. |
| [**Shared Ground**](examples/shared-ground/README.md) | 32 bars · 122 / 126 BPM · Verse / Chorus | Flagship arrangement-space song: shared song harmony & swing, reusable `Chorus` overriding key/harmony/tempo/feel & pinning values, multi-lane `TR-909` kit, inline transform chains, `Variation`, and lane-triggered ducking. |
| [**Midnight Pulse**](examples/midnight-pulse/project.json) | 32 bars · 124 BPM · D Harmonic Minor | Four-section arrangement (`Verse`, `Chorus` with harmony override, `Break`), instance-level lane silence, multi-lane kit, `Acid Sweep` Macro, and `Kick Duck`. |
| [**Iron Circuit**](examples/iron-circuit/README.md) | 48 bars · 132 BPM · Acid Electro | `TR-808` + `TR-909` multi-zone kits, Detroit chord sampler, 303 acid ladder, wavefolded bass, nested `Group → Group` routing, all 8 FX and 8 Macros. |
| [**Glass Cathedral**](examples/glass-cathedral/README.md) | 32 bars · 108 BPM · Ambient / IDM | Pure synthesis, polymetric `7 × 11` phasing, reverse canons, triplet random arps, sub-step celesta chimes, and automated spatial sends. |
| [**Fivefold Live**](examples/fivefold-live/README.md) | 60 bars / 62-bar take · Acid Performance | Full keyboard performance in Jam Mode (`1–9` sections, `q–i` lane builds, bar-quantized harmony edit & undo) saved as a replayable take. |
| [**Signal Garden**](examples/material-lab/README.md) | 10 bars · Authoring Lab | Compact composition plus 6 headless key-script sessions exercising derivations, forks vs. frozen snapshots, and placement-local overrides. |
| [**Agent Session**](examples/agent-session/README.md) | JSONL Scripts · `--ctl` / MCP | Typed `Action` automation with revision guards (`--script` / `--stdio`) and live control over `--ctl` and `cadence mcp`. |

---

## What's Inside

### Two-Axis Material Rack, Sound Rack & Direct Manipulation

A freely tiled BSP workspace of pinnable **Lenses** (**`Score`**, **`Material Rack`**, **`Sound Rack`**, **`Mixer`**, **`Map`**) pairs direct pointer manipulation with stationary left-hand verbs and dwell-free capsule radials:

- **One Rack grammar on both axes:** Select any placement on the **Score** to open its upstream composition chain in the **Material Rack** (`Panel | Patchbay`, clickable stage strip + Piano Roll / Step Grid / Curve / `INPUT → OUTPUT` diff, `Trace step` provenance, `Uses` cross-highlighting, `This visit` / `Shared source` edit scope); select any lane or bus to open its **Sound Rack** (Macro Circuit + Drill-In + `Patchbay` + `Zones` + terminal `Out`).
- **Direct manipulation & zero-modal creation:** Drag dials, faders, clips, piano-roll notes, quantized gate handles, 2D curves, and patch cables directly (`Shift` `0.1×` fine, `Alt+Click` reset); double-click empty Score lanes to create and place material, click `+ Lane` / `+ Stage`, and press `R` for inline rename.
- **Dwell-free Capsule Radials & Phrase Bloom:** `Right-Click` / `Q` opens contextual marking and sculpt pies (`G`/`T`/`V`/`Z` for navigation, transport, view, and layout); `Middle-Click` toggles on-canvas `Phrase Bloom` melodic continuation.
- **Perform live (`Alt`) & search anywhere:** `Alt+1..0` / `Alt+q..p` / `Alt+m/s/x/c` / `Alt+Enter` for live performance, `Cmd/Ctrl+J` for Jam Mode, `` ` `` / `Cmd/Ctrl+K` for the Action Palette, and `?` for searchable Help.
- Full reference: [Material Rack and Sound Rack](docs/spec/arrangement-space.md#material-rack-and-sound-rack) · [Lenses & Interaction Spec](docs/spec/lenses-and-interaction.md) · [Design System](docs/spec/design-system.md).

### Modular Rack & Preset Library

Every instrument is a unified Eurorack **Rack** (`Panel | Patchbay | Zones`) — from single-voice synths and samplers to multi-zone velocity-layered drum kits with choke groups:

- **11 patchable modules:** VCO (unison + 2× through-zero FM), Sampler (RIFF loop/root metadata), Noise, ADSR/Hold-Decay/Multi-Burst Env, LFO, multi-mode Filter (incl. 4-pole `AcidLowPass`), VCA/RingMod, Drive, LoFi, 32-mode physical Resonator, and Out.
- **Patchbay & Quick Panel:** Patch bipolar attenuverter cables (including safe 1-sample `z-1` feedback loops) and pin favorite controls onto the per-instrument Quick Panel.
- **Preset Browser** (Action Palette → **Browse Rack Presets**) · Browse external MIT-licensed kits (`TR-808`, `TR-909`, `EDM Kit`), single-voice drums, and synths with instant non-destructive audio preview (`Esc` reverts cleanly).
- **[Make your own 909 kit](docs/guide/03-instruments-and-assets.md#make-your-own-909-kit).** Shorten the kick in a copy of the factory project, build the synth and sampler kits, then play them side by side with the same groove.
- Full reference: [Instruments, Rack & Assets](docs/guide/03-instruments-and-assets.md).

### Mixing, Studio Effects & Graphs

An unclipped 32-bit float console feeds native effects, nested buses, and dual interactive patchable graphs of the whole project:

- **8 studio effects:** 4-band EQ, rhythmic step-envelope Filter (with browsable/editable groove banks and project-node binding), soft-knee Compressor, lookahead PDC Limiter, 3-mode 4×-oversampled Drive (`Tape` / `HardClip` / `Fold`), Chorus, dual-mode Delay (`PingPong` / `Stereo`), and Hadamard FDN Reverb.
- **Console routing:** Nested `Group → Group` buses, parallel aux sends, lane-triggered sidechain ducking, equal-power stereo panning, `+6 dB` fader headroom, and up to 8 song-level **Project Macros** (`G` → `E` → `1`) with inverted-range support.
- **Signal & Composition Graphs** (`G` → `E` → `2`) · Use the Lens pie (`V`) to choose **Signal Graph** for audio, modulation, send and duck routing, or **Composition Graph** to trace sources, transforms, lanes and instruments.
- Full reference: [Mixing, FX & Routing](docs/guide/04-mixing-fx-and-routing.md) · [Macros & Modulation](docs/guide/05-macros-and-modulation.md).

### Retained Nodes, Mixed Meters & Live Performance

Musical material stays linked and composable from first sketch to stage set:

- **Retained node algebra & sub-step editing:** Compose melodies, chords, arps, Euclidean rhythms, ratchets, swings, per-note `Control` locks, and live `Variation`s from shared sources — and sculpt fractional sub-step flams, triplets, and micro-timing directly on the Pattern piano roll and via contextual `Q` / `Right-Click` pies.
- **Song & per-section meters** (`Cmd/Ctrl+I`) · Set the song **Time Signature** (and per-section/instance meter overrides) with proportional `BarMap` bar rulers and compound `/8` beat grouping.
- **Perform & capture** · Launch lane overrides on bar boundaries from the Bank Launchpad (`G` → `W`) or **Jam Mode** (`Cmd/Ctrl+J`). Use `Alt+Enter` to stage changes. Arm a performance **Take** with `T` → `R` → `T`, then mark and keep ranges in the Take lens (`G` → `E` → `3`).
- Full reference: [Patterns & Algebra](docs/guide/02-patterns-and-algebra.md) · [Live Performance & Takes](docs/guide/07-performing-and-takes.md).

### Audio Recording, Sample Slicer, Hardware MIDI & Themes

- **Audio devices, 24-bit recording & sample edits** · Choose a device, sample rate, buffer size and input monitoring in Devices (`G` → `E` → `4`). Record from `T` → **Record & Bounce**. Use Sample (`5`) to trim, normalize, reverse or fade audio.
- **Hardware MIDI** · Point at a control and press `M` to learn a mapping. For step entry, overdubbing and automation, choose **Toggle MIDI Note + CC Recording** in the Action Palette. Devices → MIDI supports soft pickup and built-in profiles including MiniLab 3 DAW display and pad feedback.
- **File Hub & Themes** · Open File Hub (`Cmd/Ctrl+F`) for portable bundles, parallel WAV stem export and ReBirth `.rbs` import. Open Settings (`Cmd/Ctrl+,`) to choose Cadence Dark, Midnight Neon or Studio Light.
- **Virtual MIDI controller** · On macOS or Linux, run `cargo run --release --bin cadence-midi` and choose **Cadence Virtual** in Devices → MIDI. [Play notes and automate controls](docs/guide/06-devices-audio-and-midi.md#play-through-virtual-midi-ports) with the same OS ports used by hardware.
- [Audio Devices, Recording & MIDI](docs/guide/06-devices-audio-and-midi.md) covers recording, setup and troubleshooting.

---

## Visual Tour

All captures below are `1440×860` Metal GPU renders driven by real-time 48 kHz engine telemetry across *Afterglow*, *Iron Circuit*, and *Fivefold Live*.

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
| `1` · `2` · `3` · `4` · `5` in Studio | Score · Material Rack · Sound Rack · Mixer · Sample |
| `G` → `W` · `Esc` | Open Bank for launch slots and reusable material · go back |
| `Drag` · `Shift+Drag` · `Alt+Click` | Direct sculpt on dials, faders, notes, gate handles, clips, and curves · `0.1×` fine precision · reset / release live value |
| `Right-Click` / `Q` · `G` · `T` · `V` · `Z` | Dwell-free contextual, Go/Lens, Transport, View, and Layout capsule radials |
| `` ` `` or `Cmd/Ctrl+K` | Fuzzy Action Palette |
| `R` · `D` · `X` · `W` · `S` · `A` · `0` | Hover-first rename, duplicate, delete, mute/bypass, solo, audition, reset |
| `Double-click` lane · `+ Lane` · `+ New` / `+ Branch` | Zero-modal creation for patterns, lanes/racks, and derived materials |
| `Middle-Click` *(Pattern Notes)* | Toggle on-canvas `Phrase Bloom` melodic continuation halo |
| `Space` · `Home` · `\` | Play/pause · stop · toggle loop |
| `M` · `R` in Devices → MIDI | MIDI Learn · rescan MIDI ports |
| Action Palette → **Toggle MIDI Note + CC Recording** | Arm or disarm MIDI recording |
| `Cmd/Ctrl+J` · `Alt+1..0` / `Alt+q..p` | Jam Mode · live performance |

---

## Headless CLI, Remote Control & MCP

Use `target/release/cadence` in place of `cadence` below if the binary is outside your path. For a headless CLI without the default audio, MIDI, GUI or ReBirth features, build with `cargo build --release --no-default-features`. The following examples assume the default build.

```sh
# Validate score integrity, mixed-meter length, control warnings, and sample readiness
cadence --project examples/demo/project.json --check

# Render deterministic 48 kHz WAV + telemetry report, or parallel per-channel stems
cadence --project examples/demo/project.json --render afterglow.wav --render-report report.json
cadence --project examples/demo/project.json --stems afterglow-stems/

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

- **User Guide ([cadence.fm](https://cadence.fm)):** [Overview](docs/guide/README.md) · [Quick Tour](docs/guide/01-quick-tour.md) · [Patterns & Algebra](docs/guide/02-patterns-and-algebra.md) · [Instruments & Assets](docs/guide/03-instruments-and-assets.md) · [Mixing, FX & Routing](docs/guide/04-mixing-fx-and-routing.md) · [Macros & Modulation](docs/guide/05-macros-and-modulation.md) · [Audio & MIDI](docs/guide/06-devices-audio-and-midi.md) · [Live Performance & Takes](docs/guide/07-performing-and-takes.md) · [CLI & `--ctl`](docs/guide/08-cli-scripting-and-live-ctl.md)
- **Quality goal** · Help make Cadence a production-grade instrument. [Test what must stay stable and assess what should improve](docs/verification.md#regression-testing-and-quality-assessment).
- **Architecture & Specs:** [ARCHITECTURE.md](ARCHITECTURE.md) · [Arrangement Space](docs/spec/arrangement-space.md) · [Material & Timing](docs/spec/material-and-timing.md) · [DSP & Audio Engine](docs/spec/dsp-and-audio-engine.md) · [Lenses & Interaction](docs/spec/lenses-and-interaction.md) · [Design System](docs/spec/design-system.md) · [Protocols](docs/spec/protocols.md)
- **Development:** [CONTRIBUTING.md](CONTRIBUTING.md) · [Verification & Testing](docs/verification.md) · [Issues & Roadmap](https://github.com/cadencefm/cadence/issues) · [MIT License](LICENSE)
