# Cadence `feat/main-lenses` — Active Backlog

> **Scope:** Open items only (git history records all completed work). Organized by **user impact** and **execution dependencies** so each labeled unit can be shipped and verified cleanly.
>
> **Invariants:** Follow [AGENTS.md](AGENTS.md) (zero legacy shims, SPOT/DRY, RT audio safety, 32-bit float headroom) and [docs/DESIGN_SYSTEM.md](docs/DESIGN_SYSTEM.md) (quiet resting hairlines, zero hardcoded RGBA outside `theme.rs`, Slug text, proportional `ui_scale` across `85%–150%`, zero inline keyboard hints in deck chrome).

---

## Dependency Overview

```text
Tier 3 (Modal Sheet Engine, Palette & Chrome Hygiene)
  ├── 3A. Unified Scrollable Modal Sheet Shell & Preview Safety  [FOUNDATIONAL → unlocks Settings scroll, Song Props clip, Browser buttons]
  ├── 3B. Action Palette Banded Fuzzy Ranking & InlineRename     [independent of 3A]
  └── 3C. Settings Cleanup, Keyboard-Hint Purge & Status Hygiene [best right after 3A for Settings/FileHub copy]

Tier 4 (Model & Cross-Tile Capability Extensions)
  ├── 4A. Cross-Tile Values / LFO Drag-to-Bind Wire              [extends existing MacroAssign resolver · no core schema change]
  └── 4B. Per-Module Bypass & Per-Zone Mute/Solo                 [core Rack model + engine voice eval + app hover W/S]
```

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
