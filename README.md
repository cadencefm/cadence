# Cadence

**A GPU-accelerated, keyboard-first musical studio in one native binary — where nonlinear song roadmaps, rational `960 PPQ` patterns, modular synths, drum kits, studio effects, audio recording, and stage performance share one linked musical graph.**

Built on a textureless `wgpu` + `Slug` GPU canvas (`Metal` / `Vulkan` / `DX12`) and a zero-allocation 32-bit float audio engine, Cadence keeps musical relationships connected instead of flattening them into copy-paste clips. Edit one shared chord progression or motif and your transforms, voices, filters, and nonlinear section passes follow in lockstep while you roam the 6-column Causal Starfield, dive into pure graphic Lenses, and sculpt live with keyboard, mouse, trackpad, or hardware MIDI.

> Documentation & user guide: **[cadence.fm](https://cadence.fm)** (built directly from `docs/`).

![Cadence 6-Column Causal Starfield, West Score Column, Arrangement Ribbon, and 3 Corner Moons](docs/screenshots/01b-starfield-fit.png)

---

## Why Cadence

- **For DAW producers** *(Ableton, Logic, FL Studio, Bitwig)* — Nonlinear song roadmaps (`§ SCORE` + floating Arrangement Ribbon with windowed voice micro-lanes + circular Arc-Window `ConductorOrbit`), 24-bit audio recording into project samplers, an unclipped 32-bit float console with owned bus insert chains, pre/post aux sends, lane-triggered sidechain ducking, honest stereo correlation & L/R RMS metering, and in-graph `Mix Focus [X]`.
- **For hardware & modular musicians** *(Eurorack, Elektron, 808/909/303, trackers)* — Open modular synthesis rigs (`Vco`, `Sampler`, `Noise`, `Env`, `Lfo`, `Filter`, `Drive`, `LoFi`, `Resonator`, `Vca`, 8 studio FX) grouped cleanly into foldable living Voice & Kit containers (`Split` demuxers with choke groups and per-hit parameter locks), rhythmic filter grooves, and 1-key MIDI Learn with hardware OLED/LED feedback.
- **For live coders** *(Strudel, TidalCycles, Sonic Pi)* — Shared reusable material nodes, 18 atomic `Transform` operators (incl. `ExtractRhythm` & `ExtractContour`), `Variation`, multi-hop inline event provenance (`Catch [C]` with Root A / Output B audition and Keep Here vs. Edit Shared), exact rational `960 PPQ` tuplets and ties, mixed meters, and live-auditioning Neo-Riemannian `P`/`L`/`R` Tonnetz harmony.

---

## Quick Start

Requires a current stable Rust toolchain. macOS uses `Metal` + `CoreAudio` + `CoreMIDI`; Linux uses `Vulkan` + `ALSA` (`libasound2-dev`). Pass `--silent` to run without an audio device, or `--no-default-features` for headless CLI builds.

```sh
# Launch the built-in Canonical Open-Graph Studio demo
cargo run --release

# Or open one of the included showcase projects
cargo run --release -- examples/demo/project.json

# Or start from an empty Unified Musical Graph canvas
cargo run --release -- --empty
```

### Included Showcases

| Showcase | Style & Length | Highlights |
| --- | --- | --- |
| [**Afterglow**](examples/demo/README.md) | 64 bars · 128 BPM · Modern EDM | Shared harmony driving supersaws, leads, arps, and bass; reusable sections; `Split` `EDM Kit` with per-note locks; automated `FX Sweep`; Macros; sidechain ducks. |
| [**Shared Ground**](examples/shared-ground/README.md) | 32 bars · 122 / 126 BPM · Verse / Chorus | Song harmony & swing, reusable `Chorus` overriding key/tempo/feel & pinning params, `Split` `TR-909` kit, transform chains, `Variation`, and ducking. |
| [**Midnight Pulse**](examples/midnight-pulse/project.json) | 32 bars · 124 BPM · D Harmonic Minor | Four-section nonlinear arrangement (`Verse`, `Chorus`, `Break`), activation windows, `Split` kit, `Acid Sweep` Macro, and `Kick Duck`. |
| [**Iron Circuit**](examples/iron-circuit/README.md) | 48 bars · 132 BPM · Acid Electro | `TR-808` + `TR-909` `Split` kits, chord sampler, 303 acid ladder, wavefolded bass, nested `Group → Group` routing, all 8 FX and Macros. |
| [**Glass Cathedral**](examples/glass-cathedral/README.md) | 32 bars · 108 BPM · Ambient / IDM | Pure synthesis, polymetric phasing, reverse canons, triplet arps, sub-step chimes, and automated spatial sends. |
| [**Fivefold Live**](examples/fivefold-live/README.md) | 60 bars · Acid Performance | Full keyboard performance in Jam HUD saved as a replayable `.take.jsonl` take. |
| [**Signal Garden**](examples/material-lab/README.md) | 10 bars · Authoring Lab | Compact open-graph composition exercising shared derivations, transforms, and section activation windows. |
| [**Agent Session**](examples/agent-session/README.md) | JSONL Scripts · `--ctl` / MCP | Typed `Action` automation with revision guards (`--script` / `--stdio` / `--key-script`) and live control over `--ctl` and `cadence mcp`. |

---

## What's Inside

### Stationary 6-Column Causal Starfield & Time Trio
- **6 West → East Causal Columns (`Map` Mode):** `§ SCORE` (far West, flowing Top → Bottom with staggered West-margin `LoopBack`/`D.S.`/`Volta`/`To Coda` arches, live pass progress bars & remaining-follow badges, and DoF-filtered `Activate` wires) → `◆ SOURCES` → `Δ TRANSFORMS` → `Voice Groups` (foldable living cards & translucent dashed halos with clickable `− <Group>` chips) → `◈ MIX & RETURNS` (with dedicated West aux-send gutter) → `✶ MASTER`.
- **Two-Stage Navigation:** `hjkl` moves the stationary cursor (`focus_id`, `0.0 px` camera motion); `Enter` promotes to the Living Hero (`center_id`) or dives into its full-stage graphic `Lens` (pushing exact zoom/pan onto `lens_stack`); `Backspace` / Mouse Back restores exact camera framing.
- **Floating Arrangement Ribbon (`g r`):** Proportional unrolled timeline with stacked `1.8 px` windowed voice micro-lanes, bar-accurate click/scrub seek, double-click → `ConductorOrbit`, right-click context radial, and `Alt+Click` pass Vamp lock.
- **Three Non-Redundant Corner Moons (`Alt+1..3` / `Tab`):** `TR` live-auditioning Neo-Riemannian `P`/`L`/`R` Tonnetz (+ `a` apply triad to Section key), `BL` contextual Downstream Voice Auto-Follow & pins, and `BR` performance Macros.
- **In-Graph `Mix Focus [X]` (`X` / `g x`), `270°` Macro Radial (`g m`), & Inline Provenance (`Catch [C]`):** Frame `Voice Groups → Mix & Returns → Master` right on the Starfield, sweep Macros with glowing modulation rays, or press `C` to inspect multi-hop Root A vs. Output B event provenance with A/B audition and `Keep Here` freeze vs. `Edit Shared`.

### Pure Graphic Full-Stage Lenses & Composable Radials
- **11 Dedicated Pure-Graphic Lenses:** `ConductorOrbit` (draggable circular activation-window arcs & timeline-synced playhead), `PhraseBloom` (`960 PPQ` rational tuplets/ties/chords + chord analysis), `WaveformSlice` (stereo peaks, loop brackets, transient/grid slicing, `Shift+Z` Zero-Snap, undoable offline edits), `BodeEq` (analytical filter/EQ curves + live CV sweep corridors), `AdsrCurve` (interactive breakpoints), `Oscilloscope` (trigger-locked scope + 2D unison pad), `TransferGr` (1:1 waveshaper/compressor/limiter curves + live GR), `SpaceTapModal` (Reverb/Delay/Chorus/32-mode Resonator fields), `PolyrhythmMatrix` (interactive Euclidean polygon), `TransformDiff` (multi-hop input/output roll + 2D transform pad), and `SoundstageMacro` (spatial pan/gain/width confluence console with honest stereo phase correlation & Macro routing).
- **Composable `4–8` Petal Radials & First-Class Mouse/Trackpad UX:** `{h,j,k,l}`-free `SafeTag` petals decouple `e` Sculpt from `x` Node Ops (`xx` Dissolve, `xd` Delete, `xr` Rename, `xw` Unplug), paired with right-hold marking-menu flicks (`38 px`), pointer-locked drag scrubbing (`Shift` = fine), magnetic `+18 px` drag-to-patch cables, and cursor-anchored zoom.

### Pure DSP, Presets, Hardware MIDI & Audio Recording
- **16 Pure DSP Modules & 8 Studio FX:** 100% MIT-licensed factory library (`TR-808`, `TR-909`, `EDM Kit`, 46 single-voice drums, 11 synth presets, filter groove banks) with non-destructive `PreviewSession` audition (`gs`).
- **Hardware Audio/MIDI & Formats:** 24-bit WAV recording into Samplers (`gd`), 1-key MIDI Learn + Arturia MiniLab 3 DAW feedback, portable `.cadpkg` bundles (`go`), parallel per-channel WAV stem export, clean-room ReBirth `.rbs` import (`--features rbs`, enabled by default), embedded `Intel One Mono` & `JetBrains Mono` typography, and 3 GPU themes (`Cadence Dark`, `Midnight Neon`, `Studio Light`).

---

## Visual Tour

All captures below are `1440×860` headless Metal GPU renders driven by real 48 kHz engine telemetry.

| Living Hero & Causal Starfield (`1.00×`) | In-Graph Mix Focus (`X` / `g x`) |
| --- | --- |
| ![Cadence Causal Starfield Living Hero](docs/screenshots/01-cluster-hub.png) | ![Cadence In-Graph Mix Focus](docs/screenshots/15-mix-focus.png) |

| Arc-Window `ConductorOrbit` Lens | `960 PPQ` `PhraseBloom` Lens |
| --- | --- |
| ![ConductorOrbit Lens with circular activation window arcs](docs/screenshots/05-lens-conductor-orbit.png) | ![PhraseBloom 960 PPQ Piano Roll Lens](docs/screenshots/04-lens-phrase-bloom.png) |

| `Master` Soundstage & Confluence Lens | Anchored Inline Event Provenance (`Catch [C]`) |
| --- | --- |
| ![Master Soundstage and Confluence Console Lens](docs/screenshots/08-lens-soundstage.png) | ![Anchored Catch Inline Event Provenance](docs/screenshots/16-catch-provenance.png) |

<details>
<summary>More screenshots (11 more views: Radial Sculpt, Flash Tags, Breakpoint Curve, Waveform &amp; Slice, Jam HUD, Preset Browser, Audio &amp; MIDI Devices, Action Palette, Studio Light &amp; Midnight Neon themes)</summary>

| Radial Sculpt Halo (`e`) | Flash Jump Tags (`f`) |
| --- | --- |
| ![Radial Sculpt Halo](docs/screenshots/02-radial-sculpt.png) | ![Starfield Flash Jump Tags](docs/screenshots/03-radial-flash.png) |

| `AdsrCurve` Breakpoint Lens | `WaveformSlice` Sampler Lens |
| --- | --- |
| ![AdsrCurve Breakpoint Lens](docs/screenshots/06-lens-adsr-curve.png) | ![WaveformSlice Sampler Lens](docs/screenshots/07-lens-waveform-slice.png) |

| Chromatic Jam HUD (`;`) | Sample & SubgraphPreset Browser (`gs`) |
| --- | --- |
| ![Chromatic Jam HUD](docs/screenshots/09-jam-hud.png) | ![Sample and Preset Browser](docs/screenshots/10-sheet-browser.png) |

| Audio & MIDI Devices Sheet (`gd`) | Fuzzy Action Palette (`:`) |
| --- | --- |
| ![Audio and MIDI Devices Sheet](docs/screenshots/11-sheet-devices.png) | ![Fuzzy Action Palette](docs/screenshots/12-sheet-palette.png) |

| `Studio Light` Theme | `Midnight Neon` Theme & Settings (`g,`) |
| --- | --- |
| ![Studio Light Theme](docs/screenshots/13-studio-light.png) | ![Midnight Neon Theme and Settings](docs/screenshots/14-settings-neon.png) |

</details>

---

## Essential Shortcuts

Press **`?`** anywhere in Cadence for the searchable keymap reference derived directly from the active routing catalog (or see [Workspace & Interaction Spec](docs/spec/workspace-and-interaction.md)).

| Keys | Action |
| --- | --- |
| `h/j/k/l` · `H/L` · `[`/`]` · `Esc` | Stationary roam (`0.0 px` camera) · Jump-promote · Cycle 1-hop ring · Snap to Hero / exit overlay |
| `Enter` · `Shift+Enter` · `o` · `Backspace` | Promote or dive into full-stage graphic `Lens` · Toggle Lens / peek Group · Pop `lens_stack` |
| `0` · `1` · `-`/`=` · `c` | Zoom Fit · `1.00×` · Continuous zoom step · Center camera on Hero |
| `e` · `w` · `a` · `i` · `x` · `z` | Sculpt Radial · Wire Radial · Attach sector · Splice inline · Node Ops (`xx` Dissolve, `xd` Delete) · Group & Pins |
| `X` / `g x` · `g m` · `C` · `g r` | In-Graph Mix Focus · `270°` Macro Performance Radial · `Catch` Inline Provenance · Arrangement Ribbon |
| `Alt+1..3` · `Tab` · `P/L/R` *(TR)* | Focus/cycle 3 Corner Moons (`TR` Tonnetz, `BL` Auto-Follow, `BR` Macros) · Audition Tonnetz flip (`a` apply to § Key) |
| `Space` · `t` · `c` · `;` · `:` · `?` | Play/pause (or stop audition) · Transport Radial · Cue Section · Jam HUD · Action Palette · Help |
| `gb` `gs` `go` `gd` `gt` `g,` `gP` | Master Soundstage · Sample/Preset Browser · 5-Tab FileHub · Devices · Take Journal · Settings · Song Props |

---

## Headless CLI, Remote Control & MCP

Cadence runs headlessly for CI validation, deterministic WAV and parallel stem export, kit baking, `.rbs` import, live remote control over a local Unix `--ctl` socket (`cadence ctl`), and AI co-production over stdio JSON-RPC 2.0 MCP (`cadence mcp`):

```sh
# Validate score integrity, mixed-meter length, control warnings, and sample readiness
cadence examples/demo/project.json --check

# Render deterministic 48 kHz WAV + telemetry report, or parallel per-channel stems
cadence examples/demo/project.json --render afterglow.wav --render-report report.json
cadence examples/demo/project.json --stems afterglow-stems/

# Clean-room import a ReBirth RB-338 .rbs song
cadence --import song.rbs

# Launch GUI with --ctl socket and control/inspect it from another terminal
cadence examples/iron-circuit/project.json --ctl
cadence ctl state --compact
cadence ctl action '{"op":"set_tempo","bpm":134.0}' --compact
cadence ctl keys "X"
cadence ctl listen --bars 2 --out ear.wav
cadence ctl screenshot --out eye.png

# Run as a stdio MCP server exposing cadence_state/action/keys/pointer/meters/listen/screenshot
cadence mcp
```

See [Protocols & Persistence](docs/spec/protocols.md) and [Chapter 8 · CLI, Scripting & Live Control](docs/guide/08-cli-scripting-and-live-ctl.md) for the complete reference.

---

## Contributing & License

Licensed under the [MIT License](LICENSE). See [ARCHITECTURE.md](ARCHITECTURE.md), [CONTRIBUTING.md](CONTRIBUTING.md), and [Verification & Testing](docs/verification.md) to get started.
