# Cadence

**A keyboard-driven musical studio in one native binary — where synths, drum kits, studio effects, audio recording, and stage performance share one linked musical graph.**

Built on a native `wgpu` GPU canvas (`Metal` / `Vulkan` / `DX12`) and a zero-allocation 32-bit float audio engine, Cadence keeps musical relationships connected instead of flattening them into copy-paste clips. Edit one chord in a progression and your pads, stabs, arpeggios, and bassline follow in lockstep while you ride macros, shape effects, and launch lane overrides on bar boundaries.

> Documentation & user guide: **[cadence.fm](https://cadence.fm)** (built directly from `docs/`).

![Afterglow in Cadence Arrange, Bank, and 32-bit float Output](docs/screenshots/01-arrange.png)

---

## Why Cadence

- **For DAW producers** *(Ableton, Logic, FL Studio, Bitwig)* — Arrangement timeline with mixed-meter `BarMap` rulers, reusable sections, quantized lane launching, 24-bit audio recording into project samplers, a 32-bit float mixer with nested group routing, sends, lane-triggered sidechain ducking, project macros, and studio effects — all keyboard-first with zero plugin maze.
- **For hardware & modular musicians** *(Eurorack, Elektron, 808/909/303, trackers)* — A unified Eurorack Modular Rack with patchable audio/CV modules, bipolar attenuverters, 1-sample feedback, multi-zone drum kits with choke groups and per-note `Control` locks, rhythmic filter grooves, and 1-key MIDI Learn with controller OLED/LED feedback.
- **For live coders** *(Strudel, TidalCycles, Sonic Pi)* — Composable retained node derivations, live variations, interactive fractional sub-step timing, mixed meters, and deterministic randomness — sculpted directly from the keyboard without writing code on stage.

---

## Quick Start

Requires a current stable Rust toolchain. macOS uses `Metal` + `CoreAudio` + `CoreMIDI`; Linux uses `Vulkan` + `ALSA` (`libasound2-dev`). Pass `--silent` to run without an audio device, or `--no-default-features` for headless CLI builds.

```sh
# Play the flagship melodic EDM showcase ("Afterglow")
cargo run --release -- --project examples/demo/project.json

# Or start from a blank canvas
cargo run --release -- --empty
```

### Included Showcases

| Showcase | Style & Length | Highlights |
| --- | --- | --- |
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

### Modal Keyboard Workflow

A declarative, conflict-checked keymap keeps navigation and editing cleanly separated across every deck and modal so you can sculpt fast without accidental edits:

- **Navigate safely (`NORMAL`)** with `h/j/k/l` (`H/L` tabs/chips/sections, `{`/`}` bars, `w`/`b` groups/events) — 100% mutation-safe.
- **Sculpt & reorder (`EDIT` via `e` … `Esc`)** on the home row (`h/l` fine / `H/L` coarse, `j/k` rows or pitch/value/lane, `J/K` reorder/octave, `Backspace` reset, `Enter` exact values) across decks and modals (`Settings`, `Song Properties`, `Export`), plus interactive Pattern sub-step editing (`O`, `s`, `(`/`)`, `n`/`N`, `v`/`V`).
- **Perform live (`Alt`)** from any mode (`Alt+1..0` sections, `Alt+q..p` lanes, `Alt+m/s/x/c`, `Alt+Enter`).
- **Jump anywhere** via `g<key>` / `Ctrl+<key>` decks, `&`/`gl` Links, `/` search, `?` searchable help, or the **Fuzzy Action Palette** (`:` / `Ctrl+Shift+p`).
- Full reference: [Quick Tour](docs/guide/01-quick-tour.md) · [Decks & Keymap Spec](docs/spec/decks-and-interaction.md).

### Modular Rack & Preset Library

Every instrument is a unified Eurorack **Rack** (`Panel | Patchbay | Zones`) — from single-voice synths and samplers to multi-zone velocity-layered drum kits with choke groups:

- **11 patchable modules:** VCO (unison + 2× through-zero FM), Sampler (RIFF loop/root metadata), Noise, ADSR/Hold-Decay/Multi-Burst Env, LFO, multi-mode Filter (incl. 4-pole `AcidLowPass`), VCA/RingMod, Drive, LoFi, 32-mode physical Resonator, and Out.
- **Patchbay & Quick Panel:** Patch bipolar attenuverter cables (including safe 1-sample `z-1` feedback loops) and pin favorite controls onto the per-instrument Quick Panel.
- **Preset Browser (`P`):** Browse external MIT-licensed kits (`TR-808`, `TR-909`, `EDM Kit`), single-voice drums, and synths with instant non-destructive audio preview (`Esc` reverts cleanly).
- Full reference: [Instruments, Rack & Assets](docs/guide/03-instruments-and-assets.md).

### Mixing, Studio Effects & Graphs

An unclipped 32-bit float console feeds native effects, nested buses, and dual interactive patchable graphs of the whole project:

- **8 studio effects:** 4-band EQ, rhythmic step-envelope Filter (with browsable/editable groove banks and project-node binding), soft-knee Compressor, lookahead PDC Limiter, 3-mode 2×-oversampled Drive (`Tape` / `HardClip` / `Fold`), Chorus, dual-mode Delay (`PingPong` / `Stereo`), and Hadamard FDN Reverb.
- **Console routing:** Nested `Group → Group` buses, parallel aux sends, lane-triggered sidechain ducking, equal-power stereo panning, `+6 dB` fader headroom, and up to 8 song-level **Project Macros** (`gk`) with inverted-range support.
- **Signal & Composition Graphs (`gG` → `v`):** Inspect and edit audio/modulation/send/duck routing in the **Signal Graph**, or press `v` for the **Composition Graph** to trace sources, inline transform chains, lanes, and instruments.
- Full reference: [Mixing, FX & Routing](docs/guide/04-mixing-fx-and-routing.md) · [Macros & Modulation](docs/guide/05-macros-and-modulation.md).

### Retained Nodes, Mixed Meters & Live Performance

Musical material stays linked and composable from first sketch to stage set:

- **Retained node algebra & sub-step editing:** Compose melodies, chords, arps, Euclidean rhythms, ratchets, swings, per-note `Control` locks, and live `Variation`s from shared sources — and sculpt fractional sub-step flams, triplets, and micro-timing directly in Pattern `Mode::Edit` (`O`, `s`, `(`/`)`, `n`/`N`, `v`/`V`, or Palette `"Set Note Sub-Step Offset"`).
- **Song & per-section meters (`gP`):** Set the song **Time Signature** (and per-section/instance meter overrides) with proportional `BarMap` bar rulers and compound `/8` beat grouping.
- **Perform & capture:** Launch lane overrides on bar boundaries from the Bank Launchpad (`gb`, `BankMode::Launch`) or **Jam Mode** (`gj`), batch multi-gesture drops in **Stage Mode** (`S`), fork from the playhead (`'`), and explicitly arm crash-safe performance **Takes** (`tr` / `gt`) to mark and keep ranges back into the arrangement.
- Full reference: [Patterns & Algebra](docs/guide/02-patterns-and-algebra.md) · [Live Performance & Takes](docs/guide/07-performing-and-takes.md).

### Audio Recording, Sample Slicer, Hardware MIDI & Themes

- **Audio Devices, 24-Bit Recording & Sample Edits (`gd` / `ta` / `gw`):** Select hardware input/output devices, sample rate, buffer size, and input monitoring (`Off | Auto | On`), record 24-bit WAV takes straight into a project Sampler, Node, Lane, and Placement, and apply undoable offline WAV edits (`E` in Sample deck: `Trim`, `Normalize`, `Reverse`, `Fade In`, `Fade Out`).
- **Hardware MIDI:** Hot-plug ports, 1-key MIDI Learn (`M`), real-time Note/CC/Macro recording (`R`), soft-pickup takeover, and built-in profiles (including bi-directional Arturia MiniLab 3 DAW feedback).
- **File Hub & Themes (`gf` / `g,`):** Portable bundles, parallel per-channel WAV stem export, clean-room ReBirth `.rbs` import, native OS file dialogs, embedded `JetBrains Mono` typography, and 3 GPU themes (`Cadence Dark`, `Midnight Neon`, `Studio Light`).
- Full reference: [Audio Devices, Recording & MIDI](docs/guide/06-devices-audio-and-midi.md).

---

## Visual Tour

All captures below are `1440×860` Metal GPU renders driven by real-time 48 kHz engine telemetry across *Afterglow*, *Iron Circuit*, and *Fivefold Live*.

| Interactive Signal Graph (`gG` · *Iron Circuit*) | 32-Bit Float Mixer Console (`gm` · *Afterglow*) |
| --- | --- |
| ![Iron Circuit Interactive Signal Graph](docs/screenshots/02-signal-graph.png) | ![Afterglow 32-bit float Mixer Console](docs/screenshots/03-mixer.png) |

| Eurorack Quick Panel (`gi` · *Afterglow*) | Eurorack Patchbay & `z-1` Feedback (`gi` · *Iron Circuit*) |
| --- | --- |
| ![Afterglow Eurorack Quick Panel](docs/screenshots/05-rack-panel.png) | ![Iron Circuit Eurorack Patchbay](docs/screenshots/11-rack-patchbay.png) |

| `TR-808` 2D Zones Map (`gi` · *Iron Circuit*) | Project Macros Deck (`gk` · *Iron Circuit*) |
| --- | --- |
| ![Iron Circuit TR-808 2D Zones Map](docs/screenshots/04-rack-zones.png) | ![Iron Circuit Project Macros Deck](docs/screenshots/07-macros-deck.png) |

<details>
<summary>More screenshots (11 more views: Sample Waveform &amp; Slicer Deck, Preset Browser, Filter PCF, Pattern Sub-Step Edit Roll, Action Palette, Audio &amp; MIDI Devices, Jam HUD, Take Deck, Light &amp; Neon themes)</summary>

**Sample / Waveform & Slicer Deck (`gw` · *Afterglow*)**

![Afterglow Sample Waveform and Slicer Deck](docs/screenshots/18-sample-deck.png)

| 6-Category Preset Browser (`P` · *Iron Circuit*) | Rhythmic `Filter` & Response Curve (*Iron Circuit*) |
| --- | --- |
| ![Iron Circuit Preset Browser](docs/screenshots/14-preset-browser.png) | ![Iron Circuit Rhythmic Filter](docs/screenshots/06-fx-filter-pcf.png) |

| Pattern Sub-Step Edit Roll (`gp` · *Afterglow*) | Fuzzy Action Palette (`:` / `Ctrl+Shift+p` · *Afterglow*) |
| --- | --- |
| ![Afterglow Pattern Sub-Step Edit Roll](docs/screenshots/08-pattern-substeps.png) | ![Afterglow Fuzzy Action Palette](docs/screenshots/16-action-palette.png) |

| `Devices · Audio` Interface & Input Meters (`gd`) | `Devices · MIDI` Controller & RGB Pads (`gd`) |
| --- | --- |
| ![Afterglow Devices Audio Tab](docs/screenshots/12-devices-audio.png) | ![Afterglow Devices MIDI Tab](docs/screenshots/13-devices-midi.png) |

| Jam Mode HUD & Bank Launchpad (`gj` · *Afterglow*) | Armed Take Deck & Visual Range (`gt` · *Fivefold Live*) |
| --- | --- |
| ![Afterglow Jam Mode HUD](docs/screenshots/09-jam-perform.png) | ![Fivefold Live Take Deck](docs/screenshots/15-take-deck.png) |

| `Studio Light` Theme (`g,` · *Afterglow*) | Settings & `Midnight Neon` Theme (`g,` · *Afterglow*) |
| --- | --- |
| ![Afterglow Studio Light Theme](docs/screenshots/10-studio-light.png) | ![Afterglow Settings in Midnight Neon](docs/screenshots/17-settings-neon.png) |

</details>

---

## Essential Shortcuts

Press **`?`** anywhere in Cadence for the tabbed, `/` searchable keymap reference (or see the full [Decks, Keymap & Interaction Spec](docs/spec/decks-and-interaction.md)).

| Keys | Action |
| --- | --- |
| `h/j/k/l` · `H/L` · `{`/`}` · `w/b` | Navigate, switch tabs/chips/sections, jump bars & groups (100% mutation-safe) |
| `e` … `Esc` (`h/l`, `H/L`, `j/k`, `J/K`, `Bksp`) | Enter `EDIT` mode: home-row sculpt, reorder, reset (`O`/`s`/`(`/`)`/`n`/`N`/`v`/`V` sub-step note edits) |
| `Enter` / `i` *(Pattern Notes)* / `&` or `gl` | Open link or exact value entry · `i` Step Insert · `&`/`gl` Macro & Modulation Links |
| `:` or `Ctrl+Shift+p` | Fuzzy Action Palette |
| `Space` / `Home` / `\` / `tr` | Play/pause · stop · toggle loop · arm/disarm performance Take |
| `ta` / `tA` / `ti` / `E` *(Sample)* | Toggle 24-bit WAV recording · Record dialog · input monitor · Offline WAV edits |
| `ga` `gp` `gw` `gb` `gm` `gi` `gk` `gt` `gG` `gd` `go` | Jump to any deck (`Ctrl+a/p/b/m/i/k/t/g/d/o`) |
| `gP` `gf` `B` `P` `g,` `n` | Song Properties (incl. Time Signature) · File Hub · Samples · Presets · Settings · New |
| `gj` / `S` / `Alt+1..0` / `Alt+q..p` / `Alt+m/s/x/c` | Jam Mode · Stage Mode · universal `Alt` live performance layer |
| `M` / `R` / `z1`..`z4` / `zz` | MIDI Learn · MIDI Rec · Workspace layouts · Zoom deck |

---

## Headless CLI, Remote Control & MCP

Cadence runs headlessly for CI validation, deterministic WAV and parallel stem export, kit baking, `.rbs` import, live remote control over a local Unix `--ctl` socket (`cadence ctl`), and AI co-production over stdio JSON-RPC 2.0 MCP (`cadence mcp`):

```sh
# Validate score integrity, mixed-meter length, control warnings, and sample readiness
cadence --project examples/demo/project.json --check

# Render deterministic 48 kHz WAV + telemetry report, or parallel per-channel stems
cadence --project examples/demo/project.json --render afterglow.wav --render-report report.json
cadence --project examples/demo/project.json --stems afterglow-stems/

# Clean-room import a ReBirth RB-338 .rbs song
cadence --import-rbs song.rbs

# Launch GUI with --ctl socket and control/inspect it from another terminal
cadence --project examples/iron-circuit/project.json --ctl
cadence ctl state --compact
cadence ctl action '{"op":"set_tempo","bpm":134.0}' --compact
cadence ctl keys g m Space
cadence ctl screenshot --out /tmp/cadence.png
cadence ctl listen --bars 17..25 --solo "Acid 303,808 Kit" --out /tmp/acid-check.wav

# Or bridge any MCP client onto the running --ctl session over stdio JSON-RPC 2.0
cadence mcp
```

See [CLI, Scripting & Remote Control](docs/guide/08-cli-scripting-and-live-ctl.md) and [Protocols & Persistence](docs/spec/protocols.md) for full details.

---

## Documentation & Contributing

- **User Guide ([cadence.fm](https://cadence.fm)):** [Overview](docs/guide/README.md) · [Quick Tour](docs/guide/01-quick-tour.md) · [Patterns & Algebra](docs/guide/02-patterns-and-algebra.md) · [Instruments & Assets](docs/guide/03-instruments-and-assets.md) · [Mixing, FX & Routing](docs/guide/04-mixing-fx-and-routing.md) · [Macros & Modulation](docs/guide/05-macros-and-modulation.md) · [Audio & MIDI](docs/guide/06-devices-audio-and-midi.md) · [Live Performance & Takes](docs/guide/07-performing-and-takes.md) · [CLI & `--ctl`](docs/guide/08-cli-scripting-and-live-ctl.md)
- **Architecture & Specs:** [ARCHITECTURE.md](ARCHITECTURE.md) · [Arrangement Space](docs/spec/arrangement-space.md) · [Decks & Keymap](docs/spec/decks-and-interaction.md) · [Material & Timing](docs/spec/material-and-timing.md) · [DSP & Audio Engine](docs/spec/dsp-and-audio-engine.md) · [Protocols](docs/spec/protocols.md) · [Design Decisions](docs/design-decisions.md)
- **Development:** [CONTRIBUTING.md](CONTRIBUTING.md) · [Verification & Testing](docs/verification.md) · [Issues & Roadmap](https://github.com/cadencefm/cadence/issues) · [MIT License](LICENSE)
