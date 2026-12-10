# Cadence `feat/main-lenses` — Active Backlog

> **Scope:** Open items only (git history records all completed work). Organized by **user impact** and **execution dependencies** so each labeled unit can be shipped and verified cleanly.
>
> **Invariants:** Follow [AGENTS.md](AGENTS.md) (zero legacy shims, SPOT/DRY, RT audio safety, 32-bit float headroom) and [docs/DESIGN_SYSTEM.md](docs/DESIGN_SYSTEM.md) (quiet resting hairlines, zero hardcoded RGBA outside `theme.rs`, Slug text, proportional `ui_scale` across `85%–150%`, zero inline keyboard hints in deck chrome).

---

## Dependency Overview

```text
Tier 2 (Shared Formatting, Layout & Authoring Ergonomics)
  ├── 2A. Compact Dial Formatter SPOT → Plot/Narrow-Tile Polish  [dial formatter first → unlocks Rack/FX/Zones polish]
  ├── 2B. Pattern & Arrange Composition Flow                     [independent]
  └── 2C. Deck Hotkey/Naming Unity, + Tile & Take Controls       [independent]

Tier 3 (Modal Sheet Engine, Palette & Chrome Hygiene)
  ├── 3A. Unified Scrollable Modal Sheet Shell & Preview Safety  [FOUNDATIONAL → unlocks Settings scroll, Song Props clip, Browser buttons]
  ├── 3B. Action Palette Banded Fuzzy Ranking & InlineRename     [independent of 3A]
  └── 3C. Settings Cleanup, Keyboard-Hint Purge & Status Hygiene [best right after 3A for Settings/FileHub copy]

Tier 4 (Model & Cross-Tile Capability Extensions)
  ├── 4A. Cross-Tile Values / LFO Drag-to-Bind Wire              [extends existing MacroAssign resolver · no core schema change]
  └── 4B. Per-Module Bypass & Per-Zone Mute/Solo                 [core Rack model + engine voice eval + app hover W/S]
```

---

## Tier 2 — Shared Formatting, Layout Craft & Composition Ergonomics

### 2A. Systemic Compact Dial Value Formatter → Narrow-Tile & Plot Polish
*Start with the shared compact dial formatter SPOT in `crates/gui/src/widgets/studio.rs` (or `crates/app/src/view/`), then clean downstream deck plots.*

- [ ] **Compact 270° Dial Value Formatter SPOT:**
  - Fix truncated/lossy dial readouts across Rack, Zones, and all 8 Effect lenses: preserve `ms` (`26ms`, `4.0ms`, `210ms`, `165ms` instead of `26m`/`4.0m`), clean octave units (avoid `+1.9o`), preserve decimals on sub-1 Hz rates (Chorus `0.30 Hz` currently rounds to `0`), format step delays cleanly (`3.0st` instead of `3.00…`), show bare MIDI note names inside dials (`C#2`, `G9` instead of `G9 (…` / `C#2 …` colliding with the arc), and compact 5-digit sample frame counts (`16.0k` instead of `15972` touching the ring).
- [ ] **Narrow-Tile `Rack` Wrapping & Plot Precision (`crates/gui/src/decks/{instrument/,effect/,cable_graph.rs,arrange/,pattern.rs,sample.rs}`):**
  - Wrap `VCO` and `Env` pinned controls cleanly in narrow/short `Quick` tiles instead of silently hiding their 3rd dial (`Tune`, `Release`); add horizontal overflow scroll/arrows when narrow `Quick` hides `Amp Env`/`Filter`; fix `20Hz`/`100` label collision at `150%` `ui_scale`; and eliminate `Low-pass · 3.0…` / `+ Add Sampl…` truncations.
  - Fix `Effect EQ` `L -3.2dB` callout pill clipping against the bottom `-18 dB` border and `Arrange § FORM` top dashed return arc clipping against the rail's top border.
  - Remove the empty unlabeled two-line right-hand box in the `Patchbay` bottom inspector, relieve cable badge crowding (`+0.1 st` / `+100%`), and evaluate `Patchbay` module readouts through `live_params.rs` so modulated values (`1.43 kHz`) match the Bode plot and radial instead of showing static `4.20 kHz`.
  - Add step ruler labels (`01..16`) and Y-axis ticks (`0%` / `50%` / `100%`) to the `Pattern Values` curve canvas, and offset the `Sample` `0ms` ruler label from the frame-0 cursor line.

### 2B. `Pattern` & `Arrange` Composition Flow
*Independent authoring ergonomics across `crates/app/src/` and `crates/gui/src/`.*

- [ ] **`Pattern Notes` Ergonomics:**
  - Make single `Left-Click` on empty `PianoRollBody` set the step cursor and pitch anchor (currently a no-op).
  - Stop auto-recentering the vertical pitch viewport (`pattern_pitch_scroll == None`) immediately after painting a note so consecutive note placements don't shift under the pointer.
  - Use `note_name_in_key` uniformly in Pattern toolbar & footer status readouts so flat keys (`D4 Minor`) never mix `Db5`/`Gb4` on the roll with `C#5`/`F#4` in headers.
- [ ] **`Arrange` Authoring & Empty-Start Polish:**
  - On double-clicking an empty lane, align playhead to the snapped start of the newly created clip instead of leaving it mid-clip at the first click's sub-bar step.
  - Sync default-named auto-created single-lane Synth names (`Track 1 Synth`) when renaming a freshly created lane (`Track 1` → `Lead`).
  - Align `Alt+Drag` placement duplication grid snap with its status message (currently lands at sub-bar `3.3` while reporting `"at bar 3"`), and fix `Arrange` header step readout showing `|| 028.1.1` when playhead is `001.1.1` and the selected section starts at bar `17`.
  - On `--empty` launch, auto-swap the empty `Bank` placeholder tile in `Compose` to `Rack` once the user creates the first Lane/Instrument.

### 2C. Deck Hotkey/Naming Consistency, `+ Tile` Picker & `Take` Controls
*Aligns chrome, lens switcher, and `G`/`Z` pies (`crates/app/src/`, `crates/gui/src/`).*

- [ ] **Unify Deck Shortcuts & Terminology:**
  - Reconcile `5` across bare key (`Bank`), `G → 5` / Palette (`Sample`), and `SWITCH TILE LENS` (`Graph`).
  - Rename `"3 Instrument"` → `"3 Rack"` in `GO` pie & `Help`, and standardize `"Pane"` → `"Tile"` in `LAYOUT` (`Z`) pie & `Help`.
  - Expose `Take`, `Devices`, `Effect`, and `Output` in `SWITCH TILE LENS`, make top-bar `+ Tile` open a lens picker (or add an unshown companion lens) instead of cloning an already-open `Pattern` tile, and show a subtle `MAXIMIZED` / restore indicator pill on maximized tile headers.
- [ ] **First-Class `Take` Deck Controls (`crates/gui/src/decks/take.rs`):**
  - Add a clickable `[Arm Take]` / `[Disarm]` button directly inside the `Take` deck so recording never depends on remembering chord hints.

---

## Tier 3 — Modal Sheet Consolidation, Palette Ranking & Chrome Hygiene

### 3A. Unified Scrollable Modal Sheet Shell & `PreviewSession` Safety *(Foundational for 3C)*
*Shared sheet engine across `crates/gui/src/overlays/` and `crates/app/src/{browser,preset_browser,groove_browser,file_hub,overlays}.rs`.*

- [ ] **Earned-Split (`SinglePane` / `SplitPane`) Sheet Shell & Scrollable Body:**
  - Consolidate remaining Tier 2/3 modals onto one scrollable sheet container with consistent scrollbar, mouse/trackpad `wheel` scrolling, wrapped subtitles, and revision-guarded `PreviewSession` rollback safety on sample/preset/groove browsers.
  - **Directly fixes:**
    - `Settings` overlay ignoring mouse/trackpad wheel scroll (and missing scrollbar across 19 rows).
    - `Song Properties` bottom row (`End Rule`) subtitle descenders clipped by the inner scroll rect.
    - `Sample Browser` redundant double footer hint lines.
- [ ] **Pointer-First Browser Actions & `File Hub` Tab Parity:**
  - Add clickable `[Load]` / `[Audition]` / `[Save]` / `[Fork]` buttons to `Preset Browser`, `Groove Browser`, and `Sample Browser`, and tighten truncated preview metadata lines.
  - Wire `1`–`5` tab hotkeys in `File Hub` when filter input is inactive (matching tab labels & footer), and update the status bar text when switching tabs.

### 3B. Action Palette Banded Fuzzy Ranking & `InlineRename` Polish
*Independent of `3A` (`crates/app/src/palette.rs`, `crates/gui/src/overlays/authoring.rs`).*

- [ ] **Title-Priority Banded Fuzzy Ranking in `Action Palette`:**
  - Adopt strict tier-separated ranking (`EXACT → PREFIX → WORD_BOUNDARY → SUBSTRING → ALL_TOKENS → SUBSEQUENCE → BADGE → SUBTITLE`) so queries like `"form"` surface Form/Section commands ahead of `"Transform"` substring hits.
  - Register missing Lens/Form commands (`Toggle § Form Rail`, etc.) and clean stale shortcut hints (`Assets: r`, `5 · G → 5`).
- [ ] **`InlineRename` (`R`) Visual Polish:**
  - Title dialog `RENAME · <Entity>` instead of `EXACT VALUE · Rename …`, and render a clear select-all text highlight until first keystroke or caret movement.

### 3C. `Settings` Cleanup, Remaining Keyboard-Hint Purge & Status Hygiene
*Best landed alongside or right after `3A` (`crates/app/src/{view/overlays.rs,config.rs,lib.rs}`, `crates/gui/src/`).*

- [ ] **Clean Dead & Outdated `Settings` Rows:**
  - Remove or re-wire dead rows for retired chrome (`Contextual Key Hints`, `Top-Bar DSP CPU`), sync live `Output Monitor` visibility state, update `Startup Layout` labels to `Compose` / `Sound Design` / `Mix` / `Song Map`, replace raw JSON keys (`(sample_dirs)`, `(preset_dirs)`) and `[a] Add` labels with pointer-friendly copy, and eliminate truncated `Devices Audio` / `Settings` row descriptions.
- [ ] **Purge Remaining Inline Keyboard Hints (`docs/DESIGN_SYSTEM.md` §2.2):**
  - Strip inline key hints from `Bank` (`LAUNCH` / `MATERIAL` headers), `Pattern Rhythm` & `Pattern Values` sub-headers, `Patchbay` footer, `Sample` (`WAV · W save`, `"press d to re-slice"`), `Devices` (`SILENT · Ctrl+s save`, yellow footer hint bar, stale `T → R → W` / `T → R → R / E` audio input copy), `Take` (`T → R → T arms take recording`), and `File Hub` (`[F] Native Finder`, `Backspace up`).
- [ ] **Status Bar & Top-Bar Hygiene:**
  - Refresh/clear stale status messages on deck switches, `Esc` pops, and overlay opens (`Effect → Esc → Rack`, `◆ M6 → Macros`, `File Hub → Settings`).
  - Fix `--empty` startup `apply_config` (`crates/app/src/lib.rs:2004`) clobbering clean initial status with `"Take disarmed"`, and stop truncating top-bar `AUDITION · Track …` badge.

---

## Tier 4 — Model & Cross-Tile Capability Extensions

### 4A. Cross-Tile `Values` Material & Rack `LFO`/`Env` Drag-to-Bind Wire
*Extends existing `MacroAssign` glowing Bézier drop-target resolver (`crates/gui/src/pointer/`, `crates/app/src/`) — no core schema changes.*

- [ ] Allow dragging a modulation wire directly from `Values` materials (`Pattern` / `Bank` / `Material Tree`) and Rack `LFO`/`Env` outputs across tiles onto target dials/faders, committing the control/patch link atomically.

### 4B. Per-Module Bypass & Per-Zone Mute/Solo
*Full-stack model extension (`crates/core/src/rack/`, `crates/engine/src/`, `crates/app/src/input/normal.rs`, `crates/gui/src/decks/instrument/`).*

- [ ] Add `bypassed: bool` on Rack modules and `muted: bool` / `solo: bool` on `RackZone`, evaluate them in the audio engine, render mute/solo/bypass indicators in Rack & Kit Grid, and route hover-first `W`/`S` on `HoveredEntity::RackModule` / `HoveredEntity::RackZone` directly to module bypass and zone mute/solo.
