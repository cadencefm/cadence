# Chapter 6 · Audio Devices, Recording & Hardware MIDI

> Previous: [Project Macros, Unified Addressing & Live Values](05-macros-and-modulation.md) · **Chapter 6** · Next: [Live Performance & Armed Takes](07-performing-and-takes.md)

Cadence puts your audio interface, 24-bit audio recording, hardware MIDI controllers, and global studio settings inside two dedicated, zero-friction surfaces: the unified **`Devices` (`Audio | MIDI`)** deck (`gd` / `Ctrl+d`) and **Global Settings** (`g,` / `Ctrl+,`), both persisted cleanly to your user `config.json`.

---

## 1. `Devices · Audio` Tab (`gd` / `Ctrl+d`)

Press **`gd`** or **`Ctrl+d`** to open the `Devices` deck and configure hardware audio output, input capture, latency, and engine health without restarting Cadence. Switch between the **`Audio`** and **`MIDI`** tabs anytime with **`H`/`L`**.

![Afterglow Devices Audio tab showing audio interface, stereo input meters, CPU load, and engine recovery controls](../screenshots/12-devices-audio.png)

### Engine Health & Active Stream Panel
The right-hand health panel monitors your real-time audio callback continuously:
- **`ENGINE HEALTH`:** Callback **`AUDIO CPU`** load and peak CPU marker, stream status (`RUNNING`, `SILENT`, `OVERLOADED`, `FAILED`), and **`XRUNS`** buffer overrun counter.
- **`ACTIVE STREAM`:** Active hardware device, sample rate, callback buffer size + exact buffer latency (`ms`), sample format (`32-bit float`), and channel count.
- **`AUDIO INPUT`:** Stereo L/R input peak and peak-hold meters (`dBFS`), `MON` / `ACTIVE` / `CLIP` / `SILENCE` indicators, active routing mode, and estimated round-trip latency (`ms`).

### Audio Configuration Rows (`j`/`k` navigate · `w`/`b` jump groups · `e` `EDIT`)

Navigate rows in `NORMAL` with **`j`/`k`** (`w`/`b` jump groups). Press **`e`** to enter **`EDIT`** mode (`h`/`l` cycle/adjust fine, `H`/`L` coarse, `j`/`k` step rows, `Backspace` reset to default, `Esc` return to `NORMAL`), or press **`Enter`** on any row for a picker, exact **`ValueInput`**, or immediate action:

| Group | Row | Values & Behavior |
|---|---|---|
| **`AUDIO INTERFACE`** | **`Output`** | `System Default` or any detected OS audio output device (`e` + `h`/`l` cycle; `Enter` opens device picker; `Backspace` in Edit resets to System Default). |
| | **`Sample Rate`** | `Auto (Device)` or discrete `44.1 / 48 / 88.2 / 96 / 176.4 / 192 kHz`. |
| | **`Buffer Size`** | `Auto` (`512` frames release / `1024` debug) or discrete `64 / 128 / 256 / 512 / 1024 / 2048` frames, displaying exact callback latency (`ms`) and device min/max range. |
| | **`Cue Out`** | Reserved device selector for a future independent cue bus (`Off` by default). |
| **`AUDIO INPUT & RECORDING`** | **`Input`** | `None` (no OS microphone/input stream opened) or any detected hardware audio input. Changing input settings never interrupts active output playback. |
| | **`Input Mode`** | Channel routing before metering and capture: **`Stereo (1+2)`**, **`Mono (Ch 1)`**, or **`Mono (Ch 2)`**. |
| | **`Input Monitor`** | Software monitoring policy: **`Off`** *(default — prevents speaker/mic feedback loops)*, **`Auto (Armed)`**, or **`On`** (also cycled globally anytime with **`ti`**; lights the top Chrome `● IN MON` badge when active). |
| | **`Latency Trim`** | Manual recording alignment offset (`-250.0..=+250.0 ms`, `e` + `h`/`l` fine `±1 ms`, `Enter` exact `ValueInput`, `Backspace` in Edit resets to `0.0 ms`) applied on top of measured hardware round-trip buffer latency. |
| **`ENGINE & RECOVERY`** | **`Audio Panic`** | Immediately silences all ringing voices, synths, and FX tails and clears any overload latch (`Enter`, Action Palette, or `Action::AudioPanic`). |
| | **`Restart Audio`** | Reopens the active hardware audio stream with your current device settings (`Enter` or `Action::RestartAudio`). |
| | **`Rescan Devices`** | Re-enumerates hot-plugged USB/Thunderbolt audio interfaces and MIDI ports (`Enter`, **`r`**, or `Action::RescanAudio`). |

Press **`Ctrl+s`** in `Devices` to save your Audio & MIDI device preferences to `config.json`.

### Audio CLI Overrides (Per-Session)
Override saved device settings for a single launch without mutating `config.json`:

```sh
cargo run --release -- --project examples/demo/project.json \
  --audio-device "Scarlett" \
  --buffer-size 256

# Run GUI interactively without opening any OS audio device
cargo run --release -- --project examples/demo/project.json --silent
```

---

## 2. 24-Bit WAV Audio Recording (`ta` / `tA` / `ti`)

Record vocals, hardware synths, guitars, drum machines, or external percussion straight into Cadence as **24-bit stereo WAV** files wired automatically into a portable `Sampler` Rack instrument, Lane, and Arrangement placement:

1. **Select & check your input in `Devices · Audio` (`gd` / `Ctrl+d`):** Pick your `Input` device and `Input Mode` (`Stereo (1+2)` / `Mono (Ch 1)` / `Mono (Ch 2)`), watch the stereo input meters to set clean preamp gain without clipping, and adjust `Latency Trim` if needed. If your hardware input and output run at different sample rates, Cadence converts the stream automatically.
2. **Monitor safely (`ti`):** Press **`ti`** from any deck (or send `Action::CycleInputMonitor` / `Action::ConfigureAudioInput`) to cycle input monitoring (`Off` by default to prevent acoustic feedback).
3. **Record immediately (`ta`) or open the Record Audio dialog (`tA`):**
   - **`ta`** starts/stops capture immediately using your current recording settings (`Action::ToggleAudioRecord`, `Action::StartAudioRecord`, `Action::StopAudioRecord`, `Action::CancelAudioRecord`).
   - **`tA`** opens the **Record Audio** workflow dialog to choose:
     - **Timing mode:** **`Synced`** (quantized bar-aligned punch-in/out), **`CountIn`** (bar pre-roll before punch-in), or **`Free`** (unquantized start/stop).
     - **Length:** Fixed bar count (`1..=64` bars) or manual stop.
     - **Destination:** A brand-new **`Sampler` Rack** (with Lane + Placement on the arrangement) or directly into an existing multi-zone Rack slot.
4. **Latency-trimmed portable commit:** Stopping capture waits for the lock-free post-roll compensation tail, trims round-trip latency, writes a clean 24-bit WAV under `<project>/recordings/` (or your session recordings directory for untitled projects), reloads the sample bank, and commits the Sampler Rack + Lane + Placement as a **single undoable transaction** (`u` undoes cleanly).

---

## 3. `Devices · MIDI` Tab (`H`/`L`, `M`, `R`)

Cadence treats hardware MIDI controllers as first-class instruments—with hot-plugging, 1-key MIDI Learn, real-time Note+CC recording, soft-pickup takeover, Focused Smart Macros, and bi-directional LED/OLED feedback.

```sh
cargo run --release -- --list-midi
cargo run --release -- --project examples/demo/project.json \
  --midi-in "MiniLab" --midi-out "MiniLab"
```

![Afterglow Devices MIDI tab showing Arturia MiniLab 3 DAW profile, RGB performance pads, Focused Smart Macros, MIDI monitor, and mappings](../screenshots/13-devices-midi.png)

The **`MIDI`** tab presents **Performance Pads** (RGB mirrors), **Project + Smart Macros (`Knobs 1–8`)**, vertical **`DEVICE & PROFILE`** rows (`IN`, `OUT`, `Profile`, `Pads`, `Pickup`) above **`MAPPINGS`**, and a **`LIVE MIDI MONITOR`** log on the right:

| Keys in `Devices · MIDI` | Action |
|---|---|
| `H`/`L` | Switch between **`Audio`** and **`MIDI`** tabs |
| `j`/`k` · `w`/`b` | Move vertically across `DEVICE & PROFILE` (`IN`, `OUT`, `Profile`, `Pads`, `Pickup`) and `MAPPINGS` |
| **`e`** … **`Esc`** (`EDIT` mode) | **`h`/`l`** cycles active port, profile (`generic` / `standard_cc` / `minilab3_daw`), pad mode (`notes` / `sections` / `mutes`), soft pickup, or mapping value mode (`Abs`, `Rel±`, `Rel64`, `Trig`, `Tog`, `Mom`); **`j`/`k`** steps rows; **`Backspace`** resets |
| `Enter` / `M` | Open port/profile picker, toggle Pickup, or arm/re-learn selected mapping |
| `a` · `v` · `r` | Add mapping (`a`) · toggle invert (`v`) · rescan OS MIDI ports (`r`) |
| `x` / `X` | Delete focused user mapping (`x`) · clear all user mappings (`X`, confirm-guarded) |
| `R` | Arm/disarm MIDI Note, Chord & CC automation recording |
| `Ctrl+s` | Persist Audio & MIDI ports, profile, pad mode, pickup, and learned mappings to `config.json` |

### 1-Key MIDI Learn (`M`) & Unlearn (`M` then `x`)
From anywhere in Cadence, focus a target and press **`M`**:
- Focused control inside an **Instrument Rack** (`Panel`, `Patchbay` cable attenuverter, or `Zones`), **Effect**, **Channel**, **Lane**, or **Placement** deck
- Focused slot `M1–M8` inside **Project Macros (`gk`)**
- Selected channel strip inside **Mixer (`gm`)**
- Selected launchable node card inside **Bank Launchpad (`gb`)**

Cadence arms Learn (and displays `MIDI LEARN` on hardware OLEDs). Move any CC knob, fader, Pitch Bend, or Note pad to bind it immediately and save it globally. Press **`M` then `x`** to unlearn the focused target, or **`Esc`** to cancel.

### MIDI Note, Chord & CC Automation Recording (`R`)
Press **`R`** (or your hardware **Record** MMC button) to arm recording:
- **While Stopped (Step Entry):** Play single notes or polyphonic chords (up to 6 tones) on your MIDI keyboard to write directly into the selected literal `Notes` node and advance step-by-step.
- **While Playing (`REC · NOTE+CC`):**
  - Notes and chords overdub quantized onto the playing node (stored in degrees relative to the active conductor key, harmony, and voice transpose so what you play is what plays back!).
  - Twisting **any mapped hardware CC, Pitch Bend, or Project Macro knob** automatically records smooth `Ramp` automation points into a normalized `Values` modulation node (lazily creating the node and `Modulation` if none exists) with 1.5-second gesture undo coalescing—so one knob sweep undoes cleanly with a single **`u`**.

### Built-In Device Profiles, Smart Macros & Bi-Directional Feedback
- **Universal MMC Transport:** Standard MIDI Machine Control SysEx (Play, Stop, Pause, Record) works on every controller out of the box—even on the blank `Generic MIDI` profile.
- **Focused Smart Macros 1–8:** Profiles map 8 encoders to `FocusedMacro 0..7`, which automatically follow whichever Instrument, Effect, or Channel deck you focus (and control Project Macros `M1–M8` when outside an object deck).
- **3 Built-In Profiles** (save/load custom profile JSON files via **File Hub `gf`** → *Save* / *Import*, or switch via `Action::SetMidiProfile`):
  1. **`Generic MIDI` (`generic`):** Clean MIDI Learn canvas + MMC + `StandardCcNote` feedback.
  2. **`Standard CC` (`standard_cc`):** Knobs CC 74/71/72/93/73/75/79/78 → Focused Macros 1–8; Faders CC 22–25 → Lanes 1–3 + Master; CCs 105–109 → Loop/Stop/Play/Rec/Tap.
  3. **`Arturia MiniLab 3 (DAW)` (`minilab3_daw`):** Switch the MiniLab 3 to DAW mode (`Shift+Pad 3`) for instant 8-knob Focused Macros, 4 channel/master faders, endless main-encoder scroll/click, Shift+Pads 4–8 transport, **2-line OLED feedback** (parameter names, native units, value bars, Learn/Rec banners), and **RGB pad & transport LED feedback** via `ArturiaDaw` SysEx.

---

## 4. Global Settings & GPU Themes (`g,` / `Ctrl+,`)

Press **`g,`** (or **`Ctrl+,`**) to open **Settings & Live Timing**. Navigate rows with **`j`/`k`** (`w`/`b` jump groups), press **`e`** to adjust rows with **`h`/`l`** (`H`/`L` coarse, `Backspace` reset, `Esc` return to browse), press **`Enter`** for exact values or toggles, **`r`** to restore defaults, and **`Ctrl+s`** to write your user `config.json`.

![Afterglow Settings overlay rendered in the Midnight Neon GPU theme](../screenshots/17-settings-neon.png)

### Built-In Semantic GPU Themes
Switch **`GPU Theme`** instantly with zero restart—every deck, Bezier cable, 32-bit float meter, oscilloscope, visualizer, and HUD updates on the very next frame (zero hardcoded colors exist outside the theme palette):
- **`Cadence Dark`** *(default)* — balanced charcoal studio canvas with high-contrast cyan, amber, and violet accents for extended sessions.
- **`Midnight Neon`** *(shown above)* — deep obsidian background with luminous neon-cyan, electric-magenta, and acid-green highlights tailored for dark stages and clubs.
- **`Studio Light`** *(see [Chapter 1](01-quick-tour.md))* — crisp daylight workstation theme engineered for sunlit studios and projectors.

### Complete Settings Reference

| Group | Settings | Notes |
|---|---|---|
| **`APPEARANCE`** | **`GPU Theme`** | `Cadence Dark` · `Midnight Neon` · `Studio Light` |
| **`WORKSPACE`** | **`Startup Layout`** · **`Output Monitor`** · **`Top-Bar DSP CPU`** · **`Top-Bar Stereo Meter`** · **`Arrange Lane Meters`** · **`Contextual Key Hints`** | Default launch layout (`z1–z4`), visibility of Output (`go`), top-bar telemetry pills, Arrange gutter L/R meters, and footer key hints |
| **`TRANSPORT`** | **`Viewport Follow`** · **`Auto-Record Takes`** | Default follow mode (`tf`); opt-in automatic take arming on `Space` (default **Off** so everyday playback stays lean; **`tr`** toggles anytime) |
| **`NEW PROJECT`** | **`Default Tempo`** · **`Default Key`** · **`Default Scale`** | Starting BPM (`20–300`), root note (`C1–C6`), and scale (all 13 named scales) for new blank projects |
| **`LIVE TIMING (PROJECT)`** | **`Launch Quantize`** · **`Live Edit Timing`** · **`Late Tolerance`** | Project-level launch boundary (`c` picks a `Cycle` node), immediate vs. quantized live edits (`tE`), and `0–4` step late-hit grace window |
| **`ASSET DIRECTORIES`** | **`Sample Directories (sample_dirs)`** · **`Preset Directories (preset_dirs)`** | Persistent library roots across sessions: **`a`/`Enter`** types a path, **`F`** opens a native OS folder picker, **`x`** removes a directory, and saving automatically rescans the Sample Browser and Preset Catalog |

---

> **Next:** Work with stacked arrangement sheets (`Song`, `Section §`, `Instance ‡`, `Live`), jam over your arrangement, stage multi-lane drops, commit live improvisations, and capture crash-safe Takes in [Chapter 7 · Live Performance & Armed Takes](07-performing-and-takes.md).
