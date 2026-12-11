# Cadence `feat/main-lenses` — Active Architecture & Engineering Backlog

> **Authoritative baseline:** Every item below drives the codebase toward [ARCHITECTURE.md](ARCHITECTURE.md), [Material Rack and Sound Rack](docs/material-and-sound-racks.md), [AGENTS.md](AGENTS.md), and [`docs/spec/`](docs/spec/design-system.md).
> **Scope:** Open items only (git history records completed work). Organized strictly by **dependency order and leverage** so foundational contracts land before downstream deck/overlay work.

---

## Dependency Overview

```text
Stage 2 (Core Domain & Edge-Codec Architecture — ARCHITECTURE.md Systems 1, 2, 6)
  ├── 2A. Parse-Don't-Validate Core Types & Zero-serde Edge Quarantine (cadence-formats)
  ├── 2B. Unified Sound Rack-as-Channel Model & Engine (incl. per-module bypass & per-zone mute/solo)
  ├── 2C. Scoped Material node_overrides & Pure Stage Provenance (trace_step / Compare)
  └── 2D. Universal EntityRef & ParamRef / ParamSpec Metadata SPOT

Stage 3 (Controller Decomposition & Pure Rust Ops — ARCHITECTURE.md Systems 3 & 4)
  ├── 3A. Quarantine Wire RPC Action to Host Edge (zero serde in cadence-app)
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

## Stage 2 — Core Domain & Edge-Codec Architecture (`ARCHITECTURE.md` Systems 1, 2, 6)

### 2A. Parse-Don't-Validate Core Types & Zero-`serde` Edge Quarantine
- [ ] **Introduce validated domain primitives in `cadence-core`:** Encode `Bpm`, `EntityName<N>`, `TimeSignature`, `NoteGate`, `Velocity`, and mandatory structural `Out` fields with private fields and fallible constructors so invalid states cannot exist in memory.
- [ ] **Move all on-disk `serde` DTOs into `cadence-formats`:** Migrate native `.cadence.json` project/bundle, preset, filter-groove, MIDI-profile, config, and `.take.jsonl` `serde` DTOs (`#[serde(deny_unknown_fields)]`, `TryFrom<Dto>` / `From<&Domain>`) into `crates/formats`, share `PresetCatalog::default_roots` with `rbs/mod.rs:68`, and strip `serde` / `serde_json` from `crates/core/Cargo.toml` and `crates/engine/Cargo.toml`.
- [ ] **Make `HostIo` speak typed domain values:** Update `HostIo` to return/accept validated domain snapshots (`Project`, `InstrumentPreset`, `UserConfig`, `ImportedProject`) bridged by `CoreHostIo` + `cadence-formats`, allowing `crates/app/Cargo.toml` to drop `cadence-formats`.

### 2B. Unified Sound Rack-as-Channel Model & Engine *(subsumes former Tier 4B)*
- [ ] **Unify `InstrumentInstance`, `Channel`, and `MasterChannel` into `Rack` (`Sound Rack`):** Model every signal strip as `Rack { role: Voice | Bus | Return | Master, zones, chain, out: OutStrip, sends, output, panel_pins }`, letting Bus/Return/Master Racks host modulators and all 8 `StereoEffect` processors natively in the same modular chain, with Lanes targeting Voice Racks directly and acyclic `Bus → Bus` PDC routing.
- [ ] **Add per-module `bypassed: bool` and per-zone `muted`/`solo`:** Evaluate click-free module bypass and zone mute/solo in the engine, render indicators in the Sound Rack & Kit Zone Grid, and route hover-first `W`/`S` directly to module bypass and zone mute/solo.
- [ ] **Project Mixer Lens from Sound Rack `Out` strips:** Make Mixer a clean side-by-side console view over every Sound Rack's `OutStrip`, sends, quick processor chips, and selective routing wires.

### 2C. Scoped Material `node_overrides` & Pure Stage Provenance (`trace_step`)
- [ ] **Add visit/section-scoped `node_overrides` (`Section` & `SectionInstance`):** Thread `node_overrides: Vec<(NodeId, NodeId)>` through `EvalContext` (with cycle validation and reference pruning on commit) so editing a shared upstream node under **`This visit`** or **`Shared section`** reaches every consuming branch inside that visit (`Lush Pad` + `Arp Shimmer`) without cloning downstream transform chains.
- [ ] **Add pure stage-level evaluation trace (`trace_step`):** Expose a stateless read-only evaluator query returning per-stage input/output previews and sheet-resolution provenance (`Sounded`, `MaterialRest`, `ExplicitSilence`) at any `(visit, lane, step)` to drive Material Rack's `Trace step`, `INPUT → OUTPUT` stage diff, and Score `Compare`.

### 2D. Universal `EntityRef` & `ParamRef` / `ParamSpec` Metadata SPOT
- [ ] **Consolidate addressing and parameter metadata:** Unify `ParamAddress`, `ControlTarget`, `ValueInputTarget`, `links_ui.rs:201` formatter, and `param_ops.rs:83` `TransformOp::Control` DFS onto one closed `EntityRef` + `ParamRef`/`ParamSpec` descriptor table (bounds, taper, unit, parse, format, compact dial format, normalize, nudge, reset, capabilities).
- [ ] **Eliminate scattered duplicate parsers:** Collapse all 5 MIDI note parsers (`drafts/form.rs:731`, `zones/edit.rs:17`, `bounce.rs:121`, `value_editor.rs:1713,1770`) and duplicate BPM/percent/voice-slot parsers (`value_editor.rs:1657,1745`, `drafts/form.rs:624,698`, `drafts/plan.rs:78`) onto `ParamSpec::parse`, and consolidate sample-rate / portable-sample-locator helpers (`view/effect.rs:238` vs `visuals.rs:177`, `browser.rs:580` vs `apply/rack.rs:303`, `midi/record.rs:198`).

---

## Stage 3 — Controller Decomposition & Pure Rust Ops (`ARCHITECTURE.md` Systems 3 & 4)

### 3A. Quarantine Wire RPC `Action` to Host Edge (Zero `serde` in `cadence-app`)
- [ ] **Split wire RPC DTOs from internal controller operations:** Move the serialized JSON wire RPC schema (`--script`, `--stdio`, `--ctl`, `cadence mcp`) strictly to `src/host/protocol`, translating wire DTOs onto pure Rust `cadence-app` commands and `Document` `EditTx` commits.
- [ ] **Eliminate `self.apply(Action::...)` internal ceremony (352 sites) & overlapping command enums:** Unify internal verbs, pointer ops, radial actions, and palette commands onto pure Rust `Command` / `PointerOp` parameterized by `EntityRef` / `ParamRef` / `FocusContext`, and remove `serde` + `serde_json` from `crates/app/Cargo.toml`.

### 3B. `App` Sub-Controller Decomposition, Unified `Score` / `Material Rack` / `Sound Rack` Lenses & Draft Prune
- [ ] **Decompose `App` into privately encapsulated sub-controllers:** Move fields and impl blocks out of the monolithic `App` struct into cohesive owners (`Document`, `LiveSession` with unified `Audition` state machine, `CaptureSession`, `Workspace`, `OverlayStack`, `AssetCatalog`).
- [ ] **Consolidate onto the 5 primary self-contained Lenses (`Score`, `Material Rack`, `Sound Rack`, `Mixer`, `Map`):**
  - Move per-Lens cursor, scroll, zoom, tab, edit scope, and selection state onto each Lens instance exposing a uniform `FocusContext` / `HoverContext` (`visit`, `lane`, `entity`, `param`, `step`, `musical_scope`) driving `Follow`/`Pin` and `Uses N` cross-highlighting.
  - Replace the multi-panel `Pattern` deck (competing `MATERIAL` tree rail + upstream strip + transform bar), the standalone `Object`/`Placement`/`Lane` Inspector, and `Conductor Orbit` with **Score** (+ inline `Placement` bar + `Compare`) and **Material Rack** (`Panel | Patchbay`, clickable stage strip + full-width stage editor + `Side Inputs` + `Trace step` + `Edit scope` + `Placement Out`).
  - Keep Sound Rack's `[PINS Quick]` curated Macro Circuit tab + clickable module chips opening full-width module editors below (with Material Rack sharing the clickable stage-chip strip + full-width stage editor grammar without needing a `PINS Quick` tab).
- [ ] **Audit & prune obsolete modal wizards in `drafts/` & `picker.rs` (~10k LOC):** Delete dead/inflated multi-pane creation wizards superseded by zero-modal creation and migrate remaining justified multi-field sheets (`Bounce`, `Record`, `SavePreset`, `FreezeNode`, advanced `Authoring`) onto `PropertySheet`.

### 3C. Composable 3-Primitive `OverlayStack`, Palette Ranking & Settings Hygiene *(subsumes former Tier 3A/3B/3C controller work)*
- [ ] **Unify overlays on `OverlayStack` (`FilterPicker<T>`, `PropertySheet`/`InlineEntry`, `OverlayCard`/`Confirm`):**
  - Add revision-guarded `PreviewSession` (`original_revision` check before rollback) shared across Sample, Preset, and Groove browsers.
  - Wire pointer action buttons (`Load` / `Audition` / `Save` / `Fork`), `FileHub` `1`–`5` tab hotkeys (when filter inactive) + status updates, and `InlineRename` title (`RENAME · <Entity>`) + select-all highlight.
- [ ] **Title-priority banded fuzzy ranking in `Action Palette`:** Implement `EXACT → PREFIX → WORD_BOUNDARY → SUBSTRING → ALL_TOKENS → SUBSEQUENCE → BADGE → SUBTITLE`, register missing Lens/Form commands (`Toggle § Form Rail`, etc.), and derive all shortcut badges dynamically from live keymap bindings (fixing stale `"Assets: r"`, `"5 · G → 5"`).
- [ ] **Clean dead `Settings` rows, `ChromeView` fields & status hygiene:** Remove dead `KeyHints` / `ChromeView::hints`, `TopBarCpu` / `ChromeView::show_dsp_cpu`, write-only `SongPropRowView::adjustable` / `SettingsRowView::adjustable`, and `PatternView::edit_mode` (rename to `phrase_bloom_active`); update `Startup Layout` labels to `Compose`/`Sound Design`/`Mix`/`Song Map`, sync live `Output Monitor` toggle state, replace raw JSON config keys and `[a] Add` labels with pointer-friendly copy, eliminate truncated `Devices`/`Settings` descriptions, stop truncating top-bar `AUDITION` badge, and clear/refresh stale status messages on Lens switches, `Esc` pops, and overlay opens.

---

## Stage 4 — GUI Token Discipline, Shared Scene Primitives & Pointer Boundary (`docs/spec/design-system.md`)

### 4A. Complete `&Theme` Token Surface, Unified `OverlaySheet`, Light Polarity & Quiet Borders
- [ ] **Promote full token surface onto `&Theme`:** Expose `Theme::space` (`SpaceTokens` from `UiMetrics` — currently 0 call sites), `Theme::stroke`, `Theme::glow`, and polarity-aware tint/dim helpers; eliminate all 203 `theme.font.* ± N` arithmetic sites, redundant `ui_scale().clamp(0.85, 1.50)` clamps (11 sites), and ad-hoc `dimmed(..., 0.xx)` / glow floats.
- [ ] **Build unified scaled `OverlaySheet` (`SinglePane` / `SplitPane`):** Consolidate `Settings`, `SongProperties`, `FileHub`, `SampleBrowser`, `PresetBrowser`, `GrooveBrowser`, `Palette`, and `Help` onto one scrollable sheet primitive with wheel scroll, scrollbar, wrapped subtitles, non-overlapping FileHub tabs vs. Native Finder button, and scaled inner rows (fixing `Settings` missing scroll, `SongProperties` descender clipping, `SampleBrowser` double footer, and `150%` text collisions).
- [ ] **Fix `StudioLight` contrast & resting colored borders (`design-system.md §1.1, §1.3`):**
  - Use contrast-checked `pill_colors` foreground in `chrome.rs:345,1398`, `panel.rs:257`, and `zones.rs:175`; add `theme.is_light()` polarity adaptation to MIDI hardware pad LEDs (`decks/midi.rs:1203`).
  - Replace resting colored borders with quiet neutral hairlines across `pattern.rs:1269`, `mixer.rs:1059,1247`, `macros.rs:266,356`, `take.rs:210`, `midi.rs:1311`, `object.rs:264,380,838,965`, `placements.rs:470`, `sample.rs:1170`, `cable_graph.rs:1607,1879`, `zones.rs:181,572,835`, `cards.rs:373,519,744`, and `file_hub.rs:370`.

### 4B. Per-Lens Scaled Geometry (`85%–150%`), Shared Widget Convergence & Full Hint Purge
- [ ] **Migrate all unscaled Lenses & widgets onto single scaled `Geometry` structs:**
  - Add proportional `ui_scale` support across the 5 completely unscaled Lens families (`decks/bank.rs`, `decks/midi.rs`, `decks/sample.rs`, `decks/cable_graph.rs`, `decks/effect/*`) and fix unscaled floors/ceilings in remaining decks (`mixer`, `arrange`, `macros`, `output`, `take`, `vis`, `object`, `graph`, `instrument/*`, `layout.rs:52`) and widgets (`GrMeter` `14px` label slot, `radial_halo.rs` dashed orbit/cancel circle + deadzone rose `×`, unscaled `scale_px` clamp ceilings in `param_pill_strip.rs`).
  - Verify visually via headless Metal GPU PNGs across **`85%`, `100%`, and `150%` `ui_scale`** and dark/light themes.
- [ ] **Converge duplicate widgets & move formatting out of GUI:**
  - Route `pattern.rs:1255` Transform dials and `sample.rs:1072` dials through the shared rotary dial widget (removing inline normalization & bar-duration math from `sample.rs:408,1072`).
  - Move compact dial value formatting from `param_pill_strip.rs:228-395` into `cadence-app`/`cadence-core` `ParamSpec` (zero formatted-string re-parsing in GUI).
  - Deduplicate `RackZoneSourceKind` accents (3 copies), `arrange`/`graph` header title math, `output.rs`/`studio.rs` correlation bar height, and remove redundant occluded overlay quads in `hud.rs:325,624`.
- [ ] **Purge all remaining inline keyboard hints (`design-system.md §2.2`):**
  - Strip static shortcut walls and inline key hints from `bank.rs`, `pattern.rs` (`Rhythm`/`Values` sub-headers & `DRIVES:` strip), `arrange` (`LANES (q..p JAM)`, live badge), `macros.rs`, `take.rs` (armed banner & shortcut footer), `midi.rs` (header, Audio/MIDI yellow footers, stale `T → R → W/R/E` copy), `sample.rs` (empty/monitor banners), `object.rs`, `zones.rs`, `instrument/visuals`, and overlay/HUD footers (`palette`, `browsers`, `file_hub`, `authoring`, `settings`, `song_props`, `hud`).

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
