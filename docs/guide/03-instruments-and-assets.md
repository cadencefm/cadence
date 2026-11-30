# Chapter 3 · Modular Rack Instruments, Patchbay, Zones & Assets

> Previous: [Nodes, Chains & Arrangement Space](02-patterns-and-algebra.md) · **Chapter 3** · Next: [Mixing, FX & Signal Graph](04-mixing-fx-and-routing.md)

Every instrument in Cadence is powered by one **unified Eurorack Modular Rack** (`Rack → Zones → Modules [Panel] + Patchbay`)—combining analog/FM synthesis, stereo sampling with automatic RIFF loop metadata, bit-crushing/wavefolding, 32-mode physical modal resonators, bipolar audio-rate CV/FM patching with deterministic `z-1` feedback, and 32-zone note/velocity-layered drum kits inside a single orthogonal zero-allocation voice engine.

---

## 1. One Unified Rack Architecture (`Rack → Zones → Modules + Patchbay`)

Instead of separating synths, samplers, and drum machines into incompatible engines, every Cadence instrument is a **`Rack`**:

- **1-Zone Synths & Samplers:** A classic dual-oscillator synth, an `Acid 303` ladder lead, a single-file stereo sampler, or an experimental FM/feedback modular voice is simply a 1-zone Rack whose zone spans the full keyboard (`0..127`).
- **Multi-Zone Kits & Layered Instruments:** A drum machine (`TR-808`, `TR-909`, `EDM Kit` — either baked samples or pure synthesized kits!) or velocity-layered multisample is an N-zone Rack (up to **32 zones** and **8 choke groups**) where *every individual zone* contains its own complete modular graph (sample playback, analog/FM/modal synthesis, or both side-by-side!).
- **4 Neutral Bare Templates (`RackTemplate`):** Start fresh with zero disk dependencies from **`Init Synth`**, **`Blank Sampler`**, **`Blank Kit`**, or **`Blank Modular`**, or load any external MIT `InstrumentPreset` from `presets/`.

### Creating Instruments (`n → i` or `Action::CreateInstrument`)

Press **`n` → `i`** anywhere (or choose **New Instrument** from the `:` Action Palette) to create an instrument from a bare neutral template (`Init Synth`, `Blank Sampler`, `Blank Kit`, `Blank Modular`), any external catalog preset (`pulse-lead`, `tr-808`, `tr-909-synth`, `edm-kit`, etc.), a single audio file, or a folder of samples. In JSONL scripts and `--ctl`, use `Action::CreateInstrument` with `SoundChoice` (`{"template": "synth"}`, `{"preset": "pulse-lead"}`, `{"sampler": {"path": "samples/vox.wav"}}`, or `{"folder": {"path": "samples/kit", "label": "My Kit"}}`).

### Universal 3-Tab Instrument Deck Controls (`gi` / `Ctrl+i`)

Every instrument opens onto the **3-tab Instrument Deck**—**`Panel` | `Patchbay` | `Zones`**—obeying Cadence's modal keyboard grammar:

- **Switch Tabs:** **`H`/`L`**
- **Universal Actions (`NORMAL`):**
  - **`P`**: open the unified **6-Category Preset Browser** with instant non-destructive audio preview on scroll (also includes Save Preset & `R` reload)
  - **`r`**: rename the focused instrument (or focused module/pin/zone)
  - **`A`**: audition a note (or the focused zone at its root MIDI note)
  - **`B`**: open the **Sample Browser** to assign a WAV/FLAC/MP3/Ogg/AIFF/WavPack file to the active zone (auto-inserting `Sampler → Out.In` if the zone has no Sampler module yet)
  - **`W`**: open the focused Sampler in the dedicated **Sample / Waveform Slicer** deck (`gw`)
  - **`o`**: route output channel
  - **`M`**: arm 1-key MIDI Learn on the focused control or cable attenuverter (see [Chapter 6](06-devices-audio-and-midi.md))
  - **`&`** / **`gl`**: inspect or bind Project Macros (`M1–M8`) & Modulations targeting the focused control
  - **`X`**: delete instrument (confirmation-guarded)
- **Sculpting (`e` `EDIT` mode & exact entry):**
  - **`e`** enters **`EDIT`** mode (`h`/`l` fine adjust · `H`/`L` coarse adjust · `j`/`k` switch rows · `J`/`K` reorder pins/zones · `Backspace` reset to default or release live value · `Esc` return to `NORMAL`)
  - **`Enter`**: open unified instant-validated **Value Entry** (`1200hz`, `-3dB`, `50%`, `L35`, `+2.5 oct`) — or open the Sample Browser / link picker on link rows

---

## 2. `Panel` Tab — Quick Faceplate, 11 Orthogonal Modules & 12 Visualizers

The **`Panel`** tab gives you instant studio ergonomics without diving into cables unless you want to:

- **Horizontal Module Pill Strip:** Cycles with **`h`/`l`** across **`Quick`** (your curated `panel_pins` performance faceplate—up to **16** pinned Rack, Zone, Module, or Cable controls, which also serve as tier-1 targets for per-note `TransformOp::Control` chains) followed by every module in the active zone. Walk controls vertically with **`j`/`k`** (`w`/`b` jump groups), and reorder pins on `Quick` in **`e`** Edit mode with **`J`/`K`**.
- **GPU Visualizers (`12` Dedicated Painters):** `Quick` shows `PinnedOverview` (oscillator waveform, modulated filter response curve, primary envelope contour, and Dry Scope together); selecting any individual module pill switches to its dedicated real-time visualizer (VCO waveform + unison/FM state, Sampler 512-bin peak waveform + trim/loop markers, Noise filter tilt, Multi-Burst Env contour, LFO wave, Filter response + modulation band, Drive transfer curve, LoFi quantized staircase, Resonator 32-mode physical spectrum, VCA/RingMod transfer, or Out stereo spread/scope).
- **Direct Panel Workflows:** **`a`** opens the **Add Module** picker (`Action::RackAddModule`), **`x`** removes the focused module (the singular mandatory `Out` module is always protected), **`p`** pins or unpins the focused control on the `Quick` faceplate (`Action::RackPinControl` / `RackUnpinControl`), **`&`** / **`gl`** opens Links, and **`e`** / **`Enter`** sculpt values directly.

![Afterglow Anthem Lead Eurorack Quick Panel with visualizers and modulated cutoff sweep](../screenshots/05-rack-panel.png)

### All 11 Orthogonal Eurorack Modules (`1..=24` Modules per Zone)

Every zone executes its modules at full `f64` audio rate inside zero-allocation `ModularVoice`, strictly composing `cadence_core::dsp::*`:

| # | Module | Patchbay Column | Accepted `InPort`s | DSP Highlights & Key Parameters |
|---|---|---|---|---|
| 1 | **`Vco`** | `SOURCES` | `PitchCv`, `FmIn`, `PwCv` | Bandlimited PolyBLEP/PolyBLAMP (`Sine`, `Triangle`, `Saw`, `Pulse` with DC-compensated PWM), up to **7-voice stereo unison** (`unison_detune`, `unison_width`), `Chromatic`/`Fixed` pitch tracking, `±48 st` / `±100 ct` tuning, and **2× `Halfband2x`-oversampled through-zero linear FM** (`step_vco_bank_fm_2x`) via `FmIn`. |
| 2 | **`Sampler`** | `SOURCES` | `PitchCv`, `TrigIn` | Pure-Rust stereo sample player (**PCM/Float WAV, Ogg-in-RIFF WAV, FLAC, Ogg Vorbis, MP3, AIFF, WavPack `.wv`**) with 4-point Catmull-Rom cubic Hermite interpolation (`SamplerVoice`), automatic RIFF `smpl`/`inst`/`cue `/`labl` root, loop & slice metadata (`Off`/`Forward`/`PingPong`, `loop_xfade`), start/end trim, `one_shot`, audio-rate `PitchCv`, and external `TrigIn` retriggering. |
| 3 | **`Noise`** | `SOURCES` | *(none)* | Sample-rate-invariant `White` (`NoiseGen`) or Paul Kellet 7-pole `Pink` (`PinkFilter`) noise with dedicated TPT `highpass` (`20..18k Hz`), `lowpass` (`20..20k Hz`), and `level`—freely patchable pre- or post-filter. |
| 4 | **`Env`** | `MODULATORS` | `TrigIn` | `ModularEnv` supporting both **`Adsr`** and **`HoldDecay`** modes, `Gate`/`OneShot` trigger modes, **pre-delay** (`0..500 ms`), and **1..=8 multi-bursts** (`2..50 ms` spacing for authentic TR-909 claps & flams), plus Acid accent decay snap and click-free `3.5 ms` choke fades. |
| 5 | **`Lfo`** | `MODULATORS` | *(none)* | `Sine`, `Triangle`, `Saw`, `Square`, or `SampleHold`; free rate (`0.01..40 Hz`) or tempo-synced across 12 rhythmic divisions (`1/64..4/1`), key retrigger, and bipolar (`[-1, 1]`) vs unipolar (`[0, 1]`) polarity. |
| 6 | **`Filter`** | `PROCESSORS` | `In`, `Cv` | 5 modes: 2-pole ZDF SVF (`LowPass`, `BandPass`, `HighPass`), 1-pole `6 dB/oct` **`LowPass6`**, and 4-pole `24 dB/oct` nonlinear diode ladder **`AcidLowPass`** (with velocity accent `vel_amount` & bass compensation), plus `drive`, `key_track`, `mix`, and audio-rate octave `Cv`. |
| 7 | **`Drive`** | `PROCESSORS` | `In`, `Cv` | Stereo multi-circuit waveshaper (`Tape`, `HardClip`, West-Coast `Fold` with 2× `Halfband2x` oversampling), `asymmetry` (`-1..+1`), post-`tone` LPF, `output` trim, `mix`, DC blocker, and audio-rate `Cv`. |
| 8 | **`LoFi`** | `PROCESSORS` | `In` | Continuous mid-tread bit-depth quantizer (`bits`: `2..24`, transparently bypassed `>= 23.95`), phase-accumulating clock decimator (`sample_rate`: `500..48k Hz`), and dry/wet `mix`. |
| 9 | **`Resonator`** | `PROCESSORS` | `In`, `PitchCv`, `Cv` | Sample-rate-invariant 32-mode physical modal bank (`String`, `Bar`, `Membrane`, `Plate`; up to **4** per zone) with `Chromatic`/`Fixed` pitch (`PitchCv`), dispersion/inharmonicity (`structure`), exact `-60 dB` RT60 (`decay`), frequency damping (`brightness`, modulatable via `Cv`), strike `position`, and `mix`—plus `z-1` `Drive` feedback for realistic cymbals, plucked strings, bars, and drums. |
| 10 | **`Vca`** | `VCA / OUT` | `In`, `Cv` | Gain (`0..2`) + bias (`0..1`). Acts as a classic envelope VCA (`Env → Vca.Cv`, `bias = 0`), a parallel mixer, or a **4-quadrant audio-rate Ring Modulator** (`Vco → Vca.Cv`). |
| 11 | **`Out`** | `VCA / OUT` | `In`, `Cv` | Singular mandatory terminal sink for every zone (`gain_db` `-36..+12 dB`, `pan`, M/S stereo `spread`, optional `Cv`, DC blocker, and transparent voice safety guard). |

---

## 3. `Patchbay` Tab — Multi-Column Cables, Bipolar Attenuverters & `z-1` Feedback

Switch to **`Patchbay`** (`H`/`L`) to wire your voice directly across four color-coded signal columns—**`SOURCES`** → **`MODULATORS`** → **`PROCESSORS`** → **`VCA / OUT`**—using up to **64 patch cables per zone**.

![Iron Circuit Eurorack Patchbay showing 4 module columns, live module shimmer meters, glowing signal cables, attenuverter pills, and selected dashed z-1 feedback loop](../screenshots/11-rack-patchbay.png)

### Bipolar Attenuverter Cables, Live Activity Telemetry & `z-1` Feedback
- **Every cable is a first-class modulatable parameter:** Audio (`In`: `-200%..+200%`), `PitchCv` (`±48 st`), `FmIn` (`±100%`), `PwCv` (`±45%`), `TrigIn` (`-2..+2`), `Filter.Cv` (`±6 oct`), `Vca.Cv` (`±200%`), `Resonator.Cv` (`±100%`), and `Drive`/`Out.Cv` (`±100%`). Negative depths invert polarity for inverted filter sweeps, counter-phase audio cancellation, or negative FM feedback!
- **Live per-module & per-cable activity telemetry:** While the `Patchbay` tab is visible, the real-time audio engine streams lock-free, zero-allocation peak levels for every active module and patch cable in the focused zone—illuminating bottom shimmer bars on each module card (with amber `hot` headroom indicators above `0 dBFS`) and live energy glow along active audio, CV, pitch, FM, and `z-1` feedback cables.
- **Cycle-safe `z-1` 1-sample feedback:** Patch any downstream module back upstream (e.g., `Fold Drive → VCO.fm -28%` or `Plate → Drive → Plate`) without deadlocks or crashes. Cadence's Kahn DAG compiler automatically flags back-edges with a **1-sample delay (`z-1`)**, soft-bounds feedback energy, and renders feedback cables as glowing **arc-length-dashed Bezier curves** badged **`z-1`**.

### Patchbay Keyboard Controls

| Key | Action |
|---|---|
| `h`/`j`/`k`/`l` | Navigate 2D across Patchbay columns and module cards |
| `w`/`b` or `[`/`]` | Cycle through cables attached to the focused module (and back to module focus) |
| **`e`** … **`Esc`** (`EDIT` mode) | Auto-selects an attached cable; **`h`/`l`** fine (`H`/`L` coarse) adjusts attenuverter amount · **`j`/`k`** steps cables · **`Backspace`** resets · **`c`** patch/repatch · **`x`** cut · **`p`** pin · **`Enter`** exact `ValueInput` |
| `c` | Patch a new cable from the focused module (opens target `module.port` picker → exact attenuverter `ValueInput`) |
| `C` or `Enter` *(on cable)* | Select/edit cable amount via exact **`ValueInput`** |
| `x` | Disconnect the selected cable (or remove the focused module when no cable is selected; never `Out`) |
| `a` | Add a new module to the active zone |
| `p` / `&` (`gl`) | Pin cable to Quick Panel / open **Links** to bind a Macro or Modulation to the cable attenuverter |
| `Enter` *(on module)* | Jump straight to that module's **`Panel`** controls & visualizer |

### Typed Modular Rack Actions (`--script` / `--ctl` / MCP)

Every Panel, Patchbay, and Quick-Pin edit is backed by typed JSON `Action`s: `rack_add_module`, `rack_rename_module`, `rack_remove_module`, `rack_connect_cable`, `rack_disconnect_cable`, `rack_pin_control`, `rack_unpin_control`, and `set_param` (for `ParamAddress::{rack, zone, module, cable}`).

---

## 4. `Zones` Tab — Multi-Zone Kits, Key/Vel Splits & Unified Addressing

Switch to **`Zones`** (`H`/`L`) to build drum machines (`TR-808`, `TR-909`, `EDM Kit`) or multi-layered chromatic instruments with up to **32 zones** (`0..127` MIDI ranges, `0%..100%` velocity windows) and **8 choke groups** (e.g., Closed Hat choking Open Hat). Every zone owns its own independent Eurorack module graph—so one kit can freely combine sampled hits, pure analog/FM/modal synth pads, and hybrid layered zones!

![Iron Circuit TR-808 2D Key×Velocity zone map, horizontal zone strip, Dry Scope, and Zone Inspector](../screenshots/04-rack-zones.png)

### Navigating & Editing `Zones`
- **`h`/`l`**: move left/right across the scrollable horizontal **Zone pill strip** and synchronized **2D Key×Velocity piano-roll zone map** at the top of the deck (synced cleanly with `Panel` and `Patchbay`, so switching tabs inspects the selected zone's modules and cables!)
- **`j`/`k`** (`w`/`b` group jump): walk Zone, Voice, and Rack inspector controls below (key range, root MIDI, velocity window, zone gain/pan, choke group, sample path, links, routing)
- **`e`** (`EDIT` mode): `h`/`l` fine (`H`/`L` coarse, `Backspace` reset) adjusts the focused zone/voice/rack control, `j`/`k` steps rows, `J`/`K` reorders the active Zone in the strip, `Enter` opens exact `ValueInput` or Sample Browser, `Esc` returns to `NORMAL`
- **`a` / `d` / `x` / `r`**: open `"Add Zone…"` picker / duplicate zone / delete focused zone (at least 1 zone always remains) / rename zone
- **`B` / `A` / `&` (`gl`)**: assign a sample via Sample Browser / audition the active zone at its root MIDI note / open Links to bind Macro or Modulation curves

### Unified Parameter Addressing (`Rack`, `Zone`, `Module`, `Cable`)
Every continuous Rack bus control (`gain`, `pan`, `tune`, `cutoff`, `resonance`), Zone control (`gain`, `pan`, `glide`, `root_midi`, etc.), Module parameter (all 62 `ModuleParam`s), and Patchbay Cable attenuverter (`cable`) is addressed through one orthogonal `ParamAddress` system across `Action::SetParam`, global Modulations, per-note `TransformOp::Control` chains, section values, Project Macros, and MIDI Learn. Zone management also exposes typed actions: `zone_add`, `zone_duplicate`, `zone_remove`, `zone_select`, `zone_step`, `zone_set_sample`, `zone_load_preset`, `zone_import_folder`, `zone_rename`, `zone_set_range`, `zone_set_velocity`, and `zone_set_choke`.

### Dedicated Sample / Waveform & Slicer Deck (`gw`, or `W` from Rack)
Open any `Sampler` module on its own zoomable waveform deck (`gw` globally, or **`W`** from the Instrument Rack deck):

![Afterglow Brass Pad open in the Sample Waveform & Slicer Deck showing minimap, non-destructive crop brackets, Forward loop region, and 4 labeled slice markers](../screenshots/18-sample-deck.png)

- **Zoomable Waveform, Minimap & Time Ruler:** Scrub with **`h`/`l`** (fine) and **`H`/`L`** (coarse), jump markers with **`w`/`b`**, jump file edges with **`0`/`$`**, page with **`PgUp`/`PgDn`**, and zoom **`1.0×..128×`** with **`=`/`-`** / **`Ctrl+=`/`-`/`0`** (`z0` resets).
- **Non-Destructive Crop, Loop & Zero-Crossing Snap:** In **`e`** Edit mode, set crop bounds with **`[`** / **`]`**, loop bounds with **`{`** / **`}`** (auto-enables Forward loop), cycle loop mode (`Off` → `Forward` → `PingPong`) with **`m`**, and toggle zero-crossing snap (`SNAP ZC` / `SNAP FREE`) with **`v`**.
- **Transient, Grid & Manual Slicing:** In **`e`** Edit mode, auto-slice percussive hits with **`d`** (tunable `SENSITIVITY` and `MIN GAP` via **`j`/`k`** + **`h`/`l`** / **`Enter`**), equal-grid slice with **`D`** (`2..32` divisions), drop a manual slice at cursor with **`s`**, rename the active slice label with **`r`** (in `NORMAL`), nudge the active slice left/right with **`h`/`l`** (coalesced single undo), delete with **`x`**, clear all with **`X`**, and audition the active slice region with **`A`**.
- **One-Step Slice → Rack Kit (`K` / `Action::SliceToRackKit`):** Converts your slices into a chromatic multi-zone Rack Kit starting at **C2 (MIDI 36)** with fixed pitch, choke group 1, preserved slice labels, and an optional musically timed sequential slice `Notes` node + Lane placement (`create_node: true`) in one undoable transaction (choose **New Kit + Slice Node**, **New Kit Only**, or **Replace Current Rack**).
- **Lossless RIFF WAV Metadata Read & Write (`W` / `Action::WriteSampleRiffMetadata`):** Loading a WAV automatically imports standard RIFF `smpl`, `inst`, `cue `, and `LIST/adtl/labl` slice markers (compatible with FL Studio Edison/Slicex, Ableton, Reaper, etc.). Pressing **`W`** losslessly rewrites those metadata chunks back into the source WAV file while keeping all audio frames and unknown chunks bit-for-bit intact.
- **Offline WAV Operations (`E` menu, `T` Trim, `N` Normalize, or `Action::ProcessSample`):** Press **`E`** on the Sample deck for the 5-action Offline Edit menu (**Trim Crop → New WAV**, **Normalize Peak `-0.5 dBFS`**, **Reverse Audio & Slices**, **Fade In**, **Fade Out**), or hit **`T`** / **`N`** directly. Every operation writes a brand-new portable WAV under `samples/` (embedding updated/reversed RIFF metadata & slices) and switches the Sampler in one atomic undoable commit, so **`u` (Undo)** instantaneously restores your untouched original WAV, crop bounds, and slices.
- **Live Hardware Input Recording Waveform Monitor (`ta` / `tA` / `ti`):** When the Sample deck is focused, pressing **`ta`** targets that Sampler zone directly and switches the waveform canvas into a live hardware recording monitor—showing live stereo L/R dBFS meters, `MON` / `CLIP!` / `! DIGITAL SILENCE` pills, a real-time input oscilloscope while **Armed** (or on an empty Sampler with a running audio input), and a growing crimson waveform envelope with a live inset input scope while **Recording**. Once finalized, the new 24-bit WAV lands directly back onto the Sample deck ready to trim, normalize, or slice.

### Bounce / Resample to Sampler or Rack Zone (`tb` / `Action::Bounce`)
Resample any Lane, Node, or Arrangement bar range offline at studio quality into your project's `samples/` folder and load it immediately—either as a brand-new Sampler Rack (`BounceTarget::NewSampler`) or straight into a multi-zone Rack's active zone (`BounceTarget::RackZone`):

- Press **`tb`** in Arrange/Pattern to bounce the current selection to a new Sampler Rack, or press **`tb`** while a multi-zone **Instrument Rack** deck is focused to bounce directly into its active zone!
- Over JSONL / `--ctl`, send `Action::Bounce` with `scope` (`lane`, `node`, or `range`), `name`, `create_lane`, and `target`.

---

## 5. 6-Category Preset Browser (`P`), External MIT Catalog, File Hub & Bundles

### Unified 6-Category Preset Browser (`P`) with Instant Non-Destructive Preview
Press **`P`** on any Instrument Rack deck (or run **Browse Instrument Presets** in the `:` / `Ctrl+Shift+p` Action Palette) to explore every sound in your catalog effortlessly:

- **6 Category Filter Tabs:** Cycle **`All` | `Synth` | `Sampler` | `Drums` | `Kit` | `Modular`** with **`h`/`l`**, **`H`/`L`**, or **`Tab`/`Shift-Tab`**, alongside all **4 neutral bare templates** (`Init Synth`, `Blank Sampler`, `Blank Kit`, `Blank Modular`) plus in-browser Save Preset (`s`) and `R` catalog reload.
- **Instant Preview on Scroll:** Moving with **`j`/`k`** (or `↑`/`↓`) swaps the audio engine to each highlighted Rack non-destructively from a full `Project` snapshot (so zone modulations, per-note `Control` locks, and macro bindings are preserved cleanly during preview).
- **Search, Audition, Commit or Restore:** Press **`/`** to filter (`Enter` locks filter for `j`/`k`, `Esc` clears filter), **`A`** to audition, **`Space`** to play/pause while scrolling, **`Enter`** to commit the chosen preset as a **single undoable transaction**, or **`Esc`** to restore your exact original Rack with **zero undo entries** and unchanged `dirty()` state.

![Iron Circuit 6-category Instrument Preset Browser with non-destructive audio preview and Rack summary](../screenshots/14-preset-browser.png)

### External MIT `PresetCatalog` (Zero Compiled-In Patches)
Cadence compiles **zero hardcoded sound patches** into the binary. All **63** factory presets are editable MIT `InstrumentPreset` JSON files discovered dynamically on disk:

- **`presets/synth/` (11)** — `acid-303`, `brass-pad`, `closed-hat`, `kick`, `open-hat`, `pluck`, `pulse-lead`, `reese`, `snare`, `sub-bass`, `warm-pad`
- **`presets/drums/` (46)** — standalone analog/FM drum patches (`analog-kick`, `analog-snare`, `analog-clap`, `analog-cowbell`, `analog-rim`, `analog-tom`, `fm-hat`, `fm-cymbal`) plus all **38** individual synthesized `tr-808-*`, `tr-909-*`, and `edm-kit-*` drum voices loadable into any single zone or standalone lane
- **`presets/kits/` (6)** — multi-zone Rack kits in both baked-sample (`tr-808`, `tr-909`, `edm-kit`, reproducibly rendered with 1:1 loudness parity from `factory-sources/{tr-808,tr-909,edm-kit}/project.json` via `cadence --render-kit`) and pure synthesized (`tr-808-synth`, `tr-909-synth`, `edm-kit-synth`) flavors (see [Chapter 8](08-cli-scripting-and-live-ctl.md))
- **`presets/filter_grooves.json`** — clean-room MIT factory bank of 24 rhythmic filter grooves (`00..=23`) across 6 categories (`Pulses`, `Grooves`, `Syncopation`, `Swells`, `32nd Gates`, `Polyrhythms`), extensible up to 128 grooves (`00..=127`) via user-supplied or saved custom banks in `<project_dir>/presets/filter_grooves.json`, `~/.config/cadence/presets/filter_grooves.json`, or any arbitrary `filter_grooves.json` / `*.grooves.json` file loaded via File Hub (`Import` / `Browse` / `F` Finder), Groove Browser (`o`), Action Palette (**`Load Filter Groove Bank`**), or `Action::LoadGrooveBank` / `ReloadGrooveBank`

### Sample Browser, File Hub & Portable Bundles
- **Sample Browser (`B`, `gS`, `Ctrl+Shift+b`, or `Enter` on `Sample` rows):** Universal **`/`** instant filter (`Enter` locks filter for `j`/`k` list navigation, `Ctrl+u` clears, `Esc` clears filter then closes), off-thread audition (`A`), assign (`Enter`, auto-inserting a `Sampler → Out.In` module if the active zone has none and importing RIFF `smpl`/`inst` root/loop metadata), reload/rescan (`r`/`R`).
- **File Hub (`gf`, `Ctrl+Shift+f/o/s/e` & `Ctrl+s`):** 5-tab workspace (**`H`/`L`**, **`Tab`/`Shift-Tab`**, or **`1–5`** switch between **Quick Open** [`Ctrl+Shift+o`: New Blank Project, Recent, Bundled Examples, Live Takes], **Browse** [dedicated folder browser with parent cursor memory, **`Backspace`** up, **`~`** home, **`.`** project dir], **Save & Bundle** [`Ctrl+Shift+s`], **Import** [Filter Groove Banks, Preset Library, MIDI profiles & clean-room ReBirth `.rbs`], and **Export Audio** [`Ctrl+Shift+e`: WAV/Stems]). Quick-saving an existing project with **`Ctrl+s`** writes immediately without opening the dialog (opening Save only when untitled). Press **`e`** inside the Save/Export tabs to edit fields (`Esc` returns to browse), **`/`** to search, **`F`** in any tab to open a native OS Finder/file dialog, or **`R`** on Import to refresh the preset catalog.
- **Portable Bundles (`gf` → *Save & Bundle* or `Action::SaveBundle`):** Writes `DIR/project.json` and copies every audio file referenced by any `Sampler` module across every Rack zone into `DIR/samples/` with clean relative paths—ready to share or archive anywhere.
- **Diagnostics & Custom Paths:** Open **Inspect Project Assets** or **Reload Samples / Presets** from the Action Palette (`:` — or `Action::InspectAssets`, `ReloadSamples`, `ReloadPresets`), or open **Settings (`g,` / `Ctrl+,`)** to manage persistent **`sample_dirs`** and **`preset_dirs`** (`a` type path, `F` native folder picker, `x` delete, `Ctrl+s` save). You can also pass repeatable `--sample-dir` and `--preset-dir` flags on the CLI.

---

> **Next:** Shape, route, and meter your mix in 32-bit float with all 8 native studio effects and the interactive Signal & Composition Graphs in [Chapter 4 · Mixing, Studio FX & Signal Graph](04-mixing-fx-and-routing.md).
