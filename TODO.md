# Cadence `feat/main-lenses` — Active Architecture & Engineering Backlog

> **Authoritative baseline:** Every item below drives the codebase toward [ARCHITECTURE.md](ARCHITECTURE.md), [Material Rack and Sound Rack](docs/material-and-sound-racks.md), [AGENTS.md](AGENTS.md), and [`docs/spec/`](docs/spec/design-system.md).
> **Scope:** Open items only (git history records completed work). Organized strictly by **dependency order and leverage** so foundational contracts land before downstream deck/overlay work.

---

## Dependency Overview

```text
Stage 2 (Core Domain & Unified Racks — ARCHITECTURE.md Systems 1, 2, 6)
  ├── 2B-3. Rack-Level LFO / Env Modulators on Any Sound Rack Chain & Out Strip
  ├── 2C. Scoped Material node_overrides & Pure Stage Provenance (trace_step / Compare)
  └── 2D. Universal EntityRef & ParamRef / ParamSpec Metadata SPOT

Stage 3 (Edge serde Quarantine, Controller Decomposition & Pure Rust Ops — ARCHITECTURE.md Systems 3, 4, 6)
  ├── 3A. Final Edge serde Quarantine (cadence-formats disk DTOs + Host wire RPC; zero serde in core/app)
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

## Stage 2 — Core Domain & Unified Racks (`ARCHITECTURE.md` Systems 1, 2, 6)

### 2B-3. Unified Sound Rack Inline FX Visual Stage & Rack-Level `Lfo`/`Env` Modulators
- [ ] **Unify the Sound Rack visual stage & chip strip across `Voice`, `Bus`, `Return`, and `Master` Racks:**
  - Share one strip grammar across every Rack (`[Overview / PINS] | [Voice modules…] | [Rack LFO/Env mods + (+ Mod)] | [Stereo FX chain chips + (+ FX)] | [OUT]`), surfacing stereo `chain` FX chips on Voice Racks as well.
  - Render live visual DSP cards (reusing `decks/effect/*` curves/transfer plots/taps + primary interactive dials + quiet hairline borders + clickable `BYP`) filling the Bus/Return/Master stage alongside the right-hand `OUT` meter/dials strip (replacing the small text-only launcher boxes and removing duplicate `BUS RACK` / `→ Master` header pills), and allow selecting any FX chip or rack modulator to edit in-place inside the Sound Rack Lens.
- [ ] **Support rack-level `Lfo`/`Env` modulators on any Sound Rack (`Voice`, `Bus`, `Return`, `Master`):** Add RT-safe `RackModulator` (`LfoModule` / `EnvModule`) + `RackModLink` targeting stereo `chain` `EffectDevice` params, `OutStrip` (`gain`/`pan`), and `RackSend` amounts (e.g., auto-panning a Return delay or pumping a Bus filter) with `ParamAddress` integration, zero-modal `+ Mod` radial, and live ghost-arc feedback.

### 2C. Scoped Material `node_overrides` & Pure Stage Provenance (`trace_step`)
- [ ] **Add visit/section-scoped `node_overrides` (`Section` & `SectionInstance`):** Thread `node_overrides: Vec<(NodeId, NodeId)>` through `EvalContext` (with cycle validation and reference pruning on commit) so editing a shared upstream node under **`This visit`** or **`Shared section`** reaches every consuming branch inside that visit (`Lush Pad` + `Arp Shimmer`) without cloning downstream transform chains.
- [ ] **Add pure stage-level evaluation trace (`trace_step`):** Expose a stateless read-only evaluator query returning per-stage input/output previews and sheet-resolution provenance (`Sounded`, `MaterialRest`, `ExplicitSilence`) at any `(visit, lane, step)` to drive Material Rack's `Trace step`, `INPUT → OUTPUT` stage diff, and Score `Compare`.

### 2D. Universal `EntityRef` & `ParamRef` / `ParamSpec` Metadata SPOT
- [ ] **Consolidate addressing and parameter metadata:** Unify `ParamAddress`, `ControlTarget`, `ValueInputTarget`, `links_ui.rs:201` formatter, and `param_ops.rs:83` `TransformOp::Control` DFS onto one closed `EntityRef` + `ParamRef`/`ParamSpec` descriptor table (bounds, taper, unit, parse, format, compact dial format, normalize, nudge, reset, capabilities); remove thin BPM constant aliases (`material/types.rs:46` `TEMPO_BPM`, `config.rs:23-24` `MIN/MAX_DEFAULT_BPM`), and review held-key undo coalescing on discrete cyclers (`PlacementContext`, `SectionTimeSignature`, `PlacementPhase` in `controls.rs:1904-1924,2112-2156`).
- [ ] **Eliminate scattered duplicate parsers:** Collapse all 5 MIDI note parsers (`drafts/form.rs:731`, `zones/edit.rs:17`, `bounce.rs:121`, `value_editor.rs:1713,1770`) and duplicate BPM/percent/voice-slot parsers (`value_editor.rs:1657,1745`, `drafts/form.rs:624,698`, `drafts/plan.rs:78`) onto `ParamSpec::parse`, and consolidate sample-rate / portable-sample-locator helpers (`view/effect.rs:238` vs `visuals.rs:177`, `browser.rs:580` vs `apply/rack.rs:303`, `midi/record.rs:198`).

---

## Stage 3 — Edge `serde` Quarantine, Controller Decomposition & Pure Rust Ops (`ARCHITECTURE.md` Systems 3, 4, 6)

### 3A. Final Edge `serde` Quarantine (Zero `serde` in `cadence-core` & `cadence-app`)
- [ ] **Move all on-disk `serde` DTOs into `cadence-formats`:** Author strict `#[serde(deny_unknown_fields)]` DTOs (`TryFrom<Dto>` / `From<&Domain>`) **once** against the finalized Stage 2 domain schema (`Rack`, `node_overrides`, `ParamRef`) for native `.cadence.json` projects/bundles, presets, filter grooves, MIDI profiles, user config, and `.take.jsonl`, make `HostIo` speak strictly typed domain snapshots (with `impl<T: HostIo + ?Sized> HostIo for Arc<T>` to cut wrapper boilerplate), move `CoreHostIo` out of `crates/app/src/host_io.rs` into `src/host/io.rs`, and clean up remaining pre-unification preset/field names (`InstrumentPreset` / `FileDialogRequest::SaveInstrumentPreset` / `FileEntryKind::InstrumentPreset` in `crates/app/src/file_hub/mod.rs:121,155`, `BounceRequest::instrument_name` / `SampleLandingSpec::instrument_name` in `crates/app/src/bounce.rs:60,72`, `ZoneTriggerSpec::inst_id` in `crates/engine/src/modular_voice/mod.rs:62`, `Shared::rack_watch_inst_id` in `crates/engine/src/audio/shared.rs:526`, and stale comments in `action.rs:238`, `picker.rs:1803`, `state.rs:906,930`, `param_ops.rs:569`, `view/graph.rs:92`, `view/instrument/mod.rs:146`, `view/composition.rs:5,525`).
- [ ] **Split wire RPC DTOs from internal controller operations:** Move the serialized JSON wire RPC schema (`--script`, `--stdio`, `--ctl`, `cadence mcp`) strictly to `src/host/protocol`, translating wire DTOs onto pure Rust `cadence-app` commands and `Document` `EditTx` commits.
- [ ] **Eliminate `self.apply(Action::...)` internal ceremony (352 sites) & overlapping command enums:** Unify internal verbs, pointer ops, radial actions, and palette commands onto pure Rust `Command` / `PointerOp` parameterized by `EntityRef` / `ParamRef` / `FocusContext`, and remove `serde` + `serde_json` from both `crates/core/Cargo.toml` and `crates/app/Cargo.toml`.

### 3B. `App` Sub-Controller Decomposition, Unified `Score` / `Material Rack` / `Sound Rack` Lenses & Draft Prune
- [ ] **Decompose `App` into privately encapsulated sub-controllers:** Move fields and impl blocks out of the monolithic `App` struct into cohesive owners (`Document`, `LiveSession` with unified `Audition` state machine, `CaptureSession`, `Workspace`, `OverlayStack`, `AssetCatalog`).
- [ ] **Consolidate onto the 5 primary self-contained Lenses (`Score`, `Material Rack`, `Sound Rack`, `Mixer`, `Map`):**
  - Move per-Lens cursor, scroll, zoom, tab, edit scope, and selection state onto each Lens instance exposing a uniform `FocusContext` / `HoverContext` (`visit`, `lane`, `entity`, `param`, `step`, `musical_scope`) driving `Follow`/`Pin` and `Uses N` cross-highlighting.
  - Replace the multi-panel `Pattern` deck (competing `MATERIAL` tree rail + upstream strip + transform bar), the standalone `Object`/`Placement`/`Lane` Inspector, and `Conductor Orbit` with **Score** (+ inline `Placement` bar + `Compare`) and **Material Rack** (`Panel | Patchbay`, clickable stage strip + full-width stage editor + `Side Inputs` + `Trace step` + `Edit scope` + `Placement Out`).
  - Keep Sound Rack's `[PINS Quick]` curated Macro Circuit tab + clickable module chips opening full-width module editors below (with Material Rack sharing the clickable stage-chip strip + full-width stage editor grammar without needing a `PINS Quick` tab).
- [ ] **Audit & prune obsolete modal wizards in `drafts/` & `picker.rs` (~10k LOC):** Delete dead/inflated multi-pane creation wizards superseded by zero-modal creation and migrate remaining justified multi-field sheets (`Bounce`, `Record`, `SavePreset`, `FreezeNode`, advanced `Authoring`) onto `PropertySheet`.

### 3C. Composable 3-Primitive `OverlayStack`, Palette Ranking & Settings Hygiene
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
  - Replace resting colored borders with quiet neutral hairlines across `pattern.rs:1269`, `mixer.rs:1059,1247`, `macros.rs:266,356`, `take.rs:210`, `midi.rs:1311`, `object.rs:264,380,838,965`, `placements.rs:470`, `sample.rs:1170`, `cable_graph.rs:1607,1879`, `zones.rs:181,572,835`, `cards.rs:373,519,744`, `bus.rs:441`, and `file_hub.rs:370`.

### 4B. Per-Lens Scaled Geometry (`85%–150%`), Shared Widget Convergence & Full Hint Purge
- [ ] **Migrate all unscaled Lenses & widgets onto single scaled `Geometry` structs:**
  - Add proportional `ui_scale` support across the 5 completely unscaled Lens families (`decks/bank.rs`, `decks/midi.rs`, `decks/sample.rs`, `decks/cable_graph.rs`, `decks/effect/*`) and fix unscaled floors/ceilings and narrow split-pane truncation in remaining decks (`mixer`, `arrange`, `macros`, `output`, `take`, `vis`, `object`, `graph` column headers like `"BUSES & MASTER (7)"` clipping in Song Map split view, `instrument/*` including `BusRackView` `OUT STRIP` knob bottom label margin at narrow `150%`, `layout.rs:52`) and widgets (`GrMeter` `14px` label slot, `radial_halo.rs` dashed orbit/cancel circle + deadzone rose `×`, unscaled `scale_px` clamp ceilings in `param_pill_strip.rs`).
  - Verify visually via headless Metal GPU PNGs across **`85%`, `100%`, and `150%` `ui_scale`** and dark/light themes.
- [ ] **Converge duplicate widgets & move formatting out of GUI:**
  - Route `pattern.rs:1255` Transform dials and `sample.rs:1072` dials through the shared rotary dial widget (removing inline normalization & bar-duration math from `sample.rs:408,1072`).
  - Move compact dial value formatting from `param_pill_strip.rs:228-395` into `cadence-app`/`cadence-core` `ParamSpec` (zero formatted-string re-parsing in GUI).
  - Deduplicate `RackZoneSourceKind` accents (3 copies), `arrange`/`graph` header title math, `output.rs`/`studio.rs` correlation bar height, remove unused GUI params (`visuals/mod.rs:232` `_live_waveform`, `instrument/mod.rs:219` `focused`/`mode`), add a clickable `BYP` header pill to the focused single-module view, and remove redundant occluded overlay quads in `hud.rs:325,624`.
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
