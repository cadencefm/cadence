# Cadence `feat/main-lenses` — Active Architecture & Engineering Backlog

> **Authoritative baseline:** Every item below drives the codebase toward [ARCHITECTURE.md](ARCHITECTURE.md), [Material Rack and Sound Rack](docs/material-and-sound-racks.md), [AGENTS.md](AGENTS.md), and [`docs/spec/`](docs/spec/design-system.md).
> **Scope:** Open items only (git history records completed work). Organized strictly by **dependency order and leverage** so foundational contracts land before downstream deck/overlay work.

---

## Dependency Overview

```text
Musical correctness, persistence and deterministic playback
  ├── Occurrence identity, scoped edits and evaluation across lenses
  └── Parameter feedback, take replay and block-size parity

Stage 3 (Controller Decomposition, Unified Lenses & Pure Rust Ops — ARCHITECTURE.md Systems 3, 4, 6)
  ├── 3B. App Sub-Controller Decomposition, Unified Score / Material Rack / Sound Rack Lenses & Draft Prune
  └── 3C. Composable 3-Primitive OverlayStack, Banded Palette Ranking & Settings Hygiene

Stage 4 (GUI Token Discipline, Shared Scene Primitives & Pointer Boundary — System 5)
  ├── 4A. Complete &Theme Token Surface, Unified OverlaySheet, Light Polarity & Quiet Borders
  ├── 4B. Per-Lens Scaled Geometry (85%–150%), Shared Widget Convergence & Full Hint Purge
  └── 4C. Modular Pointer Handlers, Pure FrameView Boundary & Interaction Constant Table

Stage 5 (Cross-Tile Capabilities & User Documentation)
  ├── 5A. Cross-Tile Values / LFO / Env Drag-to-Bind Modulation Wire
  └── 5B. End-User Guide (docs/guide/*) Refresh & Regenerated Screenshots
```

---

## Musical correctness and Rust invariants

- [ ] Exercise pinned sibling Material Racks with pickups and section changes in the live editor. Align the Compose, Sound Design, and Song Map presets with the lens catalog.
- [ ] Check scoped stage insertion and rewiring, typed dial coalescing and carried per-note controls across all authoring surfaces.
- [ ] Trace held inputs through arpeggiation and fractional control sampling. Check long song-spanning material across multiple section overrides and use engine telemetry for stateful modulation.
- [ ] Enforce validated musical primitives and valid rack payloads in the domain types. Keep runtime signal feedback distinct from deterministic score evaluation.

## Stage 3 — Controller Decomposition, Unified Lenses & Pure Rust Ops (`ARCHITECTURE.md` Systems 3, 4, 6)

### 3B. `App` Draft / Picker Prune & Remaining Control Cleanup
- [ ] **Audit & prune obsolete modal wizards in `drafts/` & `picker.rs` (~10k LOC):** Delete dead/inflated multi-pane creation wizards superseded by zero-modal creation, migrate remaining justified multi-field sheets (`Bounce`, `Record`, `SavePreset`, `FreezeNode`, advanced `Authoring`) onto `PropertySheet`, and consolidate the remaining `Section*` / `Placement*` `ControlTarget` nudge arms in `crates/app/src/controls.rs` into `param_ops.rs`.

### 3C. Composable 3-Primitive `OverlayStack`, Palette Ranking & Settings Hygiene
- [ ] **Unify overlays on `OverlayStack` (`FilterPicker<T>`, `PropertySheet`/`InlineEntry`, `OverlayCard`/`Confirm`):**
  - Add revision-guarded `PreviewSession` (`original_revision` check before rollback) shared across Sample, Preset, and Groove browsers.
  - Wire pointer action buttons (`Load` / `Audition` / `Save` / `Fork`), `FileHub` `1`–`5` tab hotkeys (when filter inactive) + status updates, and `InlineRename` title (`RENAME · <Entity>`) + select-all highlight (extending `ValueInputTarget::RenameEntity(EntityRef)` in `crates/app/src/value_editor.rs:1165-1240` to cover `Zone` and `RackMod` renames once `Edit` supports them alongside `Rack`/`Lane`/`Effect`/`Macro`/`Section`/`Node`/`Module`).
  - Converge remaining overlapping `RadialCommand::Transport*` variants (`crates/app/src/radial/mod.rs`) with `StaticPaletteOp` transport commands.
- [ ] **Title-priority banded fuzzy ranking in `Action Palette`:** Implement `EXACT → PREFIX → WORD_BOUNDARY → SUBSTRING → ALL_TOKENS → SUBSEQUENCE → BADGE → SUBTITLE`, register missing Lens/Form commands (`Toggle § Form Rail`, etc.), and derive all shortcut badges dynamically from live keymap bindings (fixing stale `"Assets: r"`, `"5 · G → 5"`).
- [ ] **Clean dead `Settings` rows, `ChromeView` fields & status hygiene:** Remove dead `KeyHints` / `ChromeView::hints`, `TopBarCpu` / `ChromeView::show_dsp_cpu`, write-only `SongPropRowView::adjustable` / `SettingsRowView::adjustable`, and `PatternView::edit_mode` (rename to `phrase_bloom_active`); update `Startup Layout` labels to `Compose`/`Sound Design`/`Mix`/`Song Map`, sync live `Output Monitor` toggle state, replace raw JSON config keys and `[a] Add` labels with pointer-friendly copy, eliminate truncated `Devices`/`Settings` descriptions, stop truncating top-bar `AUDITION` badge, and clear/refresh stale status messages on Lens switches, `Esc` pops, and overlay opens.

---

## Stage 4 — GUI Token Discipline, Shared Scene Primitives & Pointer Boundary (`docs/spec/design-system.md`)

### 4A. Complete `&Theme` Token Surface, Unified `OverlaySheet`, Light Polarity & Quiet Borders
- [ ] **Promote full token surface onto `&Theme`:** Expose `Theme::space` (`SpaceTokens` from `UiMetrics` — currently 0 call sites), `Theme::stroke`, `Theme::glow`, and polarity-aware tint/dim helpers; eliminate all 203 `theme.font.* ± N` arithmetic sites, redundant `ui_scale().clamp(0.85, 1.50)` clamps (11 sites), and ad-hoc `dimmed(..., 0.xx)` / glow floats.
- [ ] **Build unified scaled `OverlaySheet` (`SinglePane` / `SplitPane`):** Consolidate `Settings`, `SongProperties`, `FileHub`, `SampleBrowser`, `PresetBrowser`, `GrooveBrowser`, `Palette`, and `Help` onto one scrollable sheet primitive with wheel scroll, scrollbar, wrapped subtitles, non-overlapping FileHub tabs vs. Native Finder button, and scaled inner rows (fixing `Settings` missing scroll, `SongProperties` descender clipping, `SampleBrowser` double footer, and `150%` text collisions).
- [ ] **Fix `StudioLight` contrast & resting colored borders (`design-system.md §1.1, §1.3`):**
  - Use contrast-checked `pill_colors` foreground in `chrome.rs:345,1398`, `panel.rs:257`, and `zones.rs:175`; add `theme.is_light()` polarity adaptation to MIDI hardware pad LEDs (`decks/midi.rs:1203`).
  - Replace resting colored borders with quiet neutral hairlines across `pattern.rs:1269`, `mixer.rs:1059,1247`, `macros.rs:266,356`, `take.rs:210`, `midi.rs:1311`, `placements.rs:470`, `sample.rs:1170`, `cable_graph.rs:1607,1879`, `zones.rs:181,572,835`, `cards.rs:373,519,744`, and `file_hub.rs:370`.
  - **Bring Phrase Bloom visual styling into sync with `design-system.md` & `radial_halo.rs`:** Update `draw_phrase_compose_halo` / `compute_phrase_compose_halo_geometry` (`crates/gui/src/decks/pattern.rs:2674-3050`) to match the unified Capsule Radial surface grammar (quiet neutral orbit, dark/light polarity-aware glass cards with crisp left accent rail and subtle border instead of bright resting colored borders + aura glow), drop `theme.font.small - N` arithmetic in favor of `FontTokens`, and scale all petal/badge/orbit metrics cleanly across `85%–150%` `ui_scale`.

### 4B. Per-Lens Scaled Geometry (`85%–150%`), Shared Widget Convergence & Full Hint Purge
- [ ] **Migrate all unscaled Lenses & widgets onto single scaled `Geometry` structs:**
  - Add proportional `ui_scale` support across the 5 completely unscaled Lens families (`decks/bank.rs`, `decks/midi.rs`, `decks/sample.rs`, `decks/cable_graph.rs`, `decks/effect/*`) and fix unscaled floors/ceilings and narrow split-pane truncation in remaining decks (`mixer`, `arrange` including extracting a `ScoreInlineBarGeometry` struct for `decks/arrange/mod.rs:906-1325`, `macros`, `output`, `take`, `vis`, `instrument/*`, `layout.rs:52`) and widgets (`GrMeter` `14px` label slot, `radial_halo.rs` dashed orbit/cancel circle + deadzone rose `×`, unscaled `scale_px` clamp ceilings in `param_pill_strip.rs`).
  - Converge the derived-stage `UPSTREAM SOURCE` preview strip in `decks/pattern.rs` (`draw_derived_view`) with `MaterialMonitorStripView` (`decks/material_rack.rs`) so Material Rack uses one source-monitoring primitive without showing both simultaneously.
  - Add a compact headerless mode to `decks/effect::draw_effect_visual_only` so tall inline FX overview cards in `decks/instrument/bus.rs:574` render without a nested second card border/sub-header, and tap post-fader Bus/Return stereo waveforms into `AudioSnapshot::track_waveform` (`crates/engine/src/mix_engine.rs`) so the Bus/Return `[OUT]` stage oscilloscope animates live during playback (currently only Voice and Master waveforms are populated).
  - Verify visually via headless Metal GPU PNGs across **`85%`, `100%`, and `150%` `ui_scale`** and dark/light themes.
- [ ] **Converge duplicate widgets & move formatting out of GUI:**
  - Route `pattern.rs:1255` Transform dials and `sample.rs:1072` dials through the shared rotary dial widget (removing inline normalization & bar-duration math from `sample.rs:408,1072`).
  - Move compact dial value formatting from `param_pill_strip.rs:228-395` onto `ParamSpec::format_compact_dial` / `App::format_param_compact_dial` (`crates/app/src/param_ops.rs:189`, dropping `#[allow(dead_code)]`, zero formatted-string re-parsing in GUI).
  - Deduplicate `RackZoneSourceKind` accents (3 copies), `arrange`/`graph` header title math, `output.rs`/`studio.rs` correlation bar height, remove unused GUI params (`visuals/mod.rs:232` `_live_waveform`, `instrument/mod.rs:219` `focused`/`mode`), add a clickable `BYP` header pill to the focused single-module view, and remove redundant occluded overlay quads in `hud.rs:325,624`.
- [ ] **Purge all remaining inline keyboard hints (`design-system.md §2.2`):**
  - Strip static shortcut walls and inline key hints from `bank.rs`, `pattern.rs` (`Rhythm`/`Values` sub-headers & `DRIVES:` strip), `arrange` (`LANES (q..p JAM)`, live badge), `macros.rs`, `take.rs` (armed banner & shortcut footer), `midi.rs` (header, Audio/MIDI yellow footers, stale `T → R → W/R/E` copy), `sample.rs` (empty/monitor banners), `zones.rs`, `instrument/visuals`, and overlay/HUD footers (`palette`, `browsers`, `file_hub`, `authoring`, `settings`, `song_props`, `hud`).

### 4C. Modular Pointer Handlers, Pure `FrameView` Boundary & Interaction Constants
- [ ] **Decompose `pointer/click.rs` (3.2k LOC) & `pointer/drag.rs` behind cohesive per-domain handlers:** Enforce strict `FrameView` + `HitMap` read-only access (removing all `app.project()`, `app.view_state()`, `app.open_*`, and `app.set_status` leaks in `click.rs:1525-1548,1905,2722-2799` and `drag.rs:652,1126,1521,1545`).
- [ ] **Unify interaction & domain constants:** Centralize ad-hoc drag-span clamps (`drag.rs:230-353,891`), wall epsilons (`click.rs:1477`), zoom factors (`overrides.rs:192`), scaled deadzones (`MARKING_RAY_DEADZONE_PX`), and `cadence-core` note gate/velocity bounds; fix EQ drag sensitivity (`drag.rs:386,432`) to use the view's `freq_high_hz`.
- [ ] **Close missing pointer `HitTarget`s & strip overflow controls:** Emit interactive `HitTarget`s on `Jam` HUD keys/pills and `LaneLayer` part pills (`overlays/hud.rs:388-704`), make Rack/Zone overflow `◀`/`▶` chevrons clickable (`panel.rs`, `zones.rs`), and add overflow indicators to `help.rs`, `split_browser.rs`, and `bank.rs` strips.

---

## Stage 5 — Cross-Tile Capabilities & User Documentation

### 5A. Cross-Tile `Values` / `LFO` / `Env` Drag-to-Bind Modulation Wire
- [ ] Extend the cross-tile `MacroAssign` Bézier drop-target resolver so dragging a modulation wire from `Values` materials (`Pattern` / `Bank` / `MATERIAL` Tree) or Rack `LFO`/`Env` outputs onto any target dial/fader commits the modulation/patch link atomically.

### 5B. End-User Guide Refresh & Regenerated Screenshots
- [ ] Update `docs/guide/01-quick-tour.md` through `08-cli-scripting-and-live-ctl.md` and regenerate `docs/screenshots/*` to match the Modeless Lenses, Unified Rack-as-Channel, and `Slug` visual baseline once Stages 1–4 settle.
