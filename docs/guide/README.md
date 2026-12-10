# Cadence User Guide

Cadence is a GPU-accelerated, keyboard-driven musical studio built around **arrangement space**: addressable musical **Nodes**, **Lanes** that own their instrument, **Sections** whose sheets override the song beneath them, and musical **Context** inherited by conductor time or by voice. Edit one harmonic progression, rhythm, or shared motif and every bassline, chord voicing, arpeggio, and filter envelope linked to it updates together—without copying or breaking the relationship.

## Where to Start (By Background)

- **Coming from a DAW (Ableton Live, Logic, FL Studio):** Start with the [Quick Tour](01-quick-tour.md) to learn decks, modal editing, and transport, then jump to [Mixing, FX & Signal Graph](04-mixing-fx-and-routing.md), [Project Macros & Modulation](05-macros-and-modulation.md), and [Audio Devices, Recording & Hardware MIDI](06-devices-audio-and-midi.md). Think of **Lanes** as instrument tracks (with voice transpose, dynamics, local feel, and live launch slots), **Nodes** as reusable musical material and transform chains, **Placements** as arranged spans on Song/Section/Instance sheets, and **Macros (`M1–M8`)** as song-wide performance racks.
- **Coming from a Hardware Groovebox, Modular Synth or Tracker (Eurorack, Elektron, Renoise, ReBirth):** You will feel right at home with the unified 11-module Eurorack Modular Rack (`Panel | Patchbay | Zones` with bipolar attenuverters, 2× through-zero FM, 32-mode physical `Resonator`, and `z-1` feedback), per-note `Control` P-locks in transform chains, `&` / `gl` Links, multi-zone drum machines (`TR-808`, `TR-909`, `EDM Kit` — baked sample & synthesized kits), rhythmic Pattern-Controlled Filtering (`Filter`), and 1-key live staging. Start with [Quick Tour](01-quick-tour.md), [Nodes, Chains & Arrangement Space](02-patterns-and-algebra.md), and [Modular Rack Instruments & Assets](03-instruments-and-assets.md).
- **Coming from Live-Coding (Strudel, TidalCycles, SuperCollider):** Jump straight into [Nodes, Chains & Arrangement Space](02-patterns-and-algebra.md) for sub-step `NoteEvent`s (offsets, conditions, probability, retriggers, chords) and all 18 composable transforms + `Variation`, then read [CLI, Scripting & Remote Control (`--ctl`)](08-cli-scripting-and-live-ctl.md) to drive a running Cadence GUI window from typed JSONL scripts or MCP agents.

---

## Deck Map & Modal Keyboard Grammar

Every workspace view in Cadence is a **deck**—either a song-level deck or an object detail deck. Cadence uses one consistent **modal keyboard grammar** across every deck with zero axis flips:

- **`NORMAL` (default — Navigate & Verbs):** Spatial cursor movement (`h j k l` + Arrows, `H J K L` tabs/sections/pages, `{`/`}` bars, `w`/`b` groups/events/breakpoints/cables) and explicit structural verbs (`Enter`, `a`, `d`, `b`, `r`, `x`/`X`, `&`/`gl`, `m`/`s`, `A`, `P`, `B`). **Never mutates parameters while browsing.**
- **`EDIT` (`e` to enter · `Esc` → `NORMAL`):** Home-row sculpting with zero `Alt` modifiers—`h`/`l` fine (`H`/`L` coarse) adjusts controls, transform parameters, cable amounts, and gates; `j`/`k` walks rows or nudges note pitches/curve values (`J`/`K` reorders `CHAIN` stages, inserts, pins, zones, bindings, or shifts octaves); `Backspace` resets to default (or releases a live value); `Enter` opens exact **Value Entry** (`ValueInput`).
- **`INSERT` (`i` on editable `Notes` · `Esc` → `NORMAL`):** Piano-keyboard step entry (`1–8` scale degrees, `z–,` 13-key chromatic notes, `Shift` accent, `<`/`>` octave, `.` rest) preserving sibling voices on existing chords.
- **`JAM` (`gj` / `Ctrl+Shift+j`) & Universal `Alt` Live Layer:** `Alt` is dedicated exclusively to live performance across every mode (`Alt+1–0` sections, `Alt+q–p` lane layers, `Alt+m/M` mute, `Alt+s/S` solo, `Alt+x/X` release, `Alt+c/C` keep, `Alt+Enter` staging). Jam locks that live layer on and adds the `z–,` chromatic piano HUD.

Press **`g<letter>`** or unshifted **`Ctrl+<letter>`** to jump straight to any docked deck, **`Ctrl+Shift+<key>`** (or direct triggers like `:`, `?`, `n`, `B`, `&`) for modals and overlays, **`z1`–`z4`** for 1-key workspace layouts, **`Tab`** to cycle focus, **`zz`** to zoom full-screen, **`zp`** to pin/unpin, **`Esc`** to unwind your trail, and **`?`** for the tabbed, **`/`** searchable Help reference.

```text
  SONG DECKS (g prefix / Ctrl+<key>)           OBJECT DECKS & MODALS (Ctrl+Shift+<key>)
  ──────────────────────────────────           ────────────────────────────────────────
  ga / Ctrl+a · Arrange (Sheets/Roll)     ───▶ gi / Ctrl+i · Instrument Rack (Panel|Patchbay|Zones)
  gb / Ctrl+b · Bank (Launchpad/Material) ───▶ Enter       · Detail Deck (Placement/Lane/Channel/FX)
  gp / Ctrl+p · Pattern (Notes/Values)    ───▶ P           · Preset / Filter Groove Browser
  gw          · Sample / Waveform Slicer  ───▶ B / gS      · Sample Browser (Ctrl+Shift+b)
  gm / Ctrl+m · Mixer (32f Strips + GR)   ───▶ gf          · File Hub (Ctrl+Shift+f/o/s/e · Ctrl+s)
  gG / Ctrl+g · Signal / Comp Graph (`v`) ───▶ gP          · Song Properties (Ctrl+Shift+i)
  gk / Ctrl+k · Project Macros (M1–M8)    ───▶ g,          · Settings & Themes (Ctrl+,)
  gd / Ctrl+d · Devices (Audio | MIDI)    ───▶ :           · Fuzzy Action Palette (Ctrl+Shift+p)
  gt / Ctrl+t · Take Deck (tr / v / X)    ───▶ gj          · Jam Mode HUD (Ctrl+Shift+j)
  go / Ctrl+o · Output Scope & Meters     ───▶ & / gl      · Links (Macros & Modulations)
```

### Quick Navigation Cheatsheet

| Prefix / Key | Action |
|---|---|
| `h/j/k/l` · `H/J/K/L` · `{`/`}` · `w/b` | Strictly navigate & switch tabs (`H/L` tabs/sections/pages · `{`/`}` meter-aware bars in Pattern · `w/b` groups/events/breakpoints/cables) |
| `e` … `Esc` | Enter **`EDIT` mode** (`h`/`l` fine · `H`/`L` coarse · `j`/`k` row/pitch/value · `J`/`K` reorder/octave · `b` bypass · `Backspace` reset · `Enter` exact) |
| `Enter` / `i` / `&` (`gl`) / `gj` / `Esc` | Open / launch / exact **Value Entry** · **Step Insert** (`Notes`) · **Links** · **Jam Mode** · unwind trail |
| `:` or `Ctrl+Shift+p` | Open **Fuzzy Action Palette** (fuzzy-search actions, decks, layouts, FX, themes, and song objects) |
| `ga` `gp` `gw` `gb` `gm` *(or `Ctrl+a/p/b/m`)* | Jump to **Arrange**, **Pattern**, **Sample/Wave**, **Bank**, or **Mixer** |
| `gi` `gk` `gt` `gG` `gd` `go` *(or `Ctrl+i/k/t/g/d/o`)* | Jump to **Instrument Rack**, **Macros**, **Take**, **Signal/Comp Graph**, **Devices (`Audio \| MIDI`)**, toggle **Output** |
| `gs` `gS`/`B` `gP` `gf` `g,` `gl`/`&` | Follow **Source**, **Sample Browser**, **Song Properties**, **File Hub**, **Settings**, **Links** |
| `Ctrl+s` · `Ctrl+Shift+o/s/e` | Quick **Save** · File Hub **Quick Open** / **Save As & Bundle** / **Export Audio** |
| `z1` `z2` `z3` `z4` | 1-key workspace presets: **Compose**, **Perform**, **Sound Design**, **Mix** |
| `zz` `zp` `zx` `zo` | **Zoom** active deck full-screen, **Pin/unpin**, **Close**, or **Only** (close others) |
| `Tab` · `A` · `?` | Cycle visible decks · universal **Audition** · open **searchable Help** (`H`/`L`/`Tab` tabs, `/` filter) |

---

## Chapters

1. [**Quick Tour: First 10 Minutes**](01-quick-tour.md) — Learn the modal keyboard grammar (`NORMAL`, `EDIT`, `INSERT`, `JAM`, `Alt` live layer), Fuzzy Action Palette, Song Properties (`gP`, including song & section time signatures), themes, transport (`tr` Take Arming & `ta` audio recording), and build a 3-lane groove.
2. [**Nodes, Chains & Arrangement Space**](02-patterns-and-algebra.md) — The four nouns (**Node**, **Lane**, **Section**, **Placement**), unnamed inline nodes vs. named Bank nodes, 5 source types + 18 transforms (`Follow`, `Velocity`, `Control`, `b` bypass) + `Variation` & `Placement.exceptions`, `ConductorSlots` & `VoiceSlots`, per-section time signatures & `BarMap`, `ContextMode` (`Follow`/`Own`/`Instance`), native sub-step `NoteEvent`s with interactive sub-step editing, and the Value Curve editor.
3. [**Modular Rack Instruments, Patchbay, Zones & Assets**](03-instruments-and-assets.md) — Unified 11-module Eurorack Modular Rack (`Panel | Patchbay | Zones`, incl. `Resonator`), cubic-Bezier cables with bipolar attenuverters & `z-1` feedback, 32-zone kits & choke groups, Sample Waveform & Slicer deck (`gw`), 6-category **Preset Browser (`P`)** with instant non-destructive audio preview, baked + synthesized drum kits, bounce-to-zone, File Hub, and portable bundles.
4. [**Mixing, Studio FX & Interactive Signal Graph**](04-mixing-fx-and-routing.md) — Vertical Mixer channel detail stack (`Fader`, `Pan`, `Inserts`, `Sends`, `Output`, `Duck`), unclipped 32-bit float metering (`-60..+6 dBFS`, `0 dB` hairline, `HOT (32f)` vs `!CLIP`), `+6 dB` console headroom, nested `Group → Group` routing, all 8 zero-alloc studio FX, and direct patching in the **Signal Graph** & **Composition Graph** (`gG` / `v`).
5. [**Project Macros, Unified Addressing & Live Values**](05-macros-and-modulation.md) — Unified `ParamAddress` across Sound, Score (`Node`/`Lane`/`Song`/`Section`), and `Macro` targets, 8 assignable Project Macros (`M1–M8`), `Section.values` / `SectionInstance.values`, exact evaluation precedence, ephemeral **Live Values** + **Keep** (breakpoint vs. flatten), Global Modulations (`&` / `gl`), and per-note `TransformOp::Control` locks.
6. [**Audio Devices, Recording & Hardware MIDI**](06-devices-audio-and-midi.md) — Unified `Devices` (`Audio | MIDI`) deck (`gd` / `Ctrl+d`), CPU/xrun/input metering, 24-bit WAV audio recording (`ta` / `tA` / `ti`), 1-key MIDI Learn (`M`), real-time Note+CC recording (`R`), hardware controller profiles & OLED/RGB feedback, plus **Global Settings & GPU Themes (`g,`)**.
7. [**Live Performance & Armed Takes**](07-performing-and-takes.md) — Arrangement sheets (`Song`, `Section §`, `Instance ‡`, `Live`), `Item::Silence`, evaluated Arrange views (`vp`/`vo`/`vr`) and event provenance, row-oriented Bank Launchpad (`gb`), Jam Mode (`gj` / `Ctrl+Shift+j`), universal `Alt` layer, quantization boundaries, live staging, `Alt+c`/`Alt+C` Keep, and explicit Take Arming (`tr` / `gt` with `v` Visual range marking & `X` discard).
8. [**CLI, Headless Rendering, Formats & Remote Control (`--ctl`)**](08-cli-scripting-and-live-ctl.md) — Offline validation (`--check` with structured `control_warnings` & meter summary), WAV/stems rendering, audio/MIDI session flags, clean-room ReBirth `.rbs` import (`--import-rbs`), factory kit rendering (`--render-kit`), `--key-script`/`--script`/`--stdio`, and controlling/auditioning a running GUI session via `--ctl`, `cadence ctl`, and `cadence mcp`.

---

## Showcase Projects & Technical Specs

### Showcase Projects (100% MIT)
- [**Afterglow**](https://github.com/cadencefm/cadence/blob/main/examples/demo/README.md) (`examples/demo/project.json`) — 64-bar modern EDM centerpiece featuring reusable `Build` & `Drop` sections with instance overrides and pinned section values, 16 lanes folding to 9 Rack instruments (including 7 kit lanes on `EDM Kit` with per-note `Control` locks), sub-step `Bell Shimmer`, 6 automated & playable Project Macros, and 20 studio FX.
- [**Shared Ground**](https://github.com/cadencefm/cadence/blob/main/examples/shared-ground/README.md) (`examples/shared-ground/project.json`) — 32-bar arrangement-space showcase built by 108 typed JSONL actions: Song Harmony & Feel, reusable `Verse` & `Chorus` sections with `ConductorSlots` & pinned `Section.values`, all three `ContextMode`s (`Follow`, `Own` pickup, `Instance` foreshadow), `VoiceSlots`, `Variation`, `Placement.exceptions`, a 3-lane `TR-909` kit, and Bank launchables across all 7 lanes.
- [**Iron Circuit**](https://github.com/cadencefm/cadence/blob/main/examples/iron-circuit/README.md) (`examples/iron-circuit/project.json`) — 48-bar Acid Electro flagship with `TR-808` & `TR-909` multi-zone Rack kits (`Control` locks on congas, clap & hats), Detroit chord `Sampler` Rack, `AcidLowPass` 303, `Fold`/`HardClip` Drive, rhythmic `Filter` PCF (`env_node_id`), nested `Percussion → Rhythm` groups, and all 8 Macros.
- [**Glass Cathedral**](https://github.com/cadencefm/cadence/blob/main/examples/glass-cathedral/README.md) (`examples/glass-cathedral/project.json`) — 32-bar generative ambient/IDM showcase with polymetric clocks (`SeededValues × Euclidean`), sub-step `Cathedral Bells`, automated Send swells, and 4 Ambient Macros.
- [**Fivefold Live**](https://github.com/cadencefm/cadence/blob/main/examples/fivefold-live/README.md) (`examples/fivefold-live/project.json`) — 60-bar performance set with a replayable `.keys.jsonl` script and deterministic `.take.jsonl` recording.
- [**Signal Garden**](https://github.com/cadencefm/cadence/blob/main/examples/material-lab/README.md) (`examples/material-lab/project.json`) — Compact 10-bar retained-material authoring lab accompanied by a deterministic `build.jsonl` script and modular `.keys.jsonl` sessions.
- **Midnight Pulse** (`examples/midnight-pulse/project.json`) — 32-bar 124 BPM D harmonic minor showcase with reusable `Verse`, `Chorus`, and `Break` sections, Song Harmony & Feel, and 6 lanes.
- [**Agent Session**](https://github.com/cadencefm/cadence/blob/main/examples/agent-session/README.md) (`examples/agent-session/session.jsonl`) — Typed JSONL `Request`/`Action` scripting session for headless and `--stdio` co-production.

### Architecture & Implementation Specs
- [Arrangement Space Spec](../spec/arrangement-space.md)
- [Lenses & Interaction Spec](../spec/lenses-and-interaction.md)
- [Design System](../spec/design-system.md)
- [Material & Timing Spec](../spec/material-and-timing.md)
- [DSP & Audio Engine Spec](../spec/dsp-and-audio-engine.md)
- [Protocols & CLI Spec](../spec/protocols.md)
- [Architecture](../../ARCHITECTURE.md) · [Verification & Testing](../verification.md)
