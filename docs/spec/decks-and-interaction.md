# GPU Presentation, Modal Keymap & Deck Contract

This specification defines the strict purity boundary between `cadence-app` and `cadence-gui`, the GPU display-list and semantic theming pipeline, the declarative conflict-checked modal keyboard grammar and global modifier boundaries, the six visual-axis deck alignments, all workspace decks and modal overlays, 24-bit audio recording, and the hardware MIDI contract.

> **Related specifications:** [Arrangement Space](arrangement-space.md) · [Material & Timing](material-and-timing.md) · [DSP & Audio Engine](dsp-and-audio-engine.md) · [Protocols & Persistence](protocols.md) · [User Guide](../guide/README.md)

---

## 1. Pure Controller (`cadence-app`) & `HostIo` Boundary

`cadence-app` owns all session state, keyboard routing, undo history (`HISTORY_LIMIT = 128`), navigation trail (capped at `32`), drafts, actions, device/recording state, MIDI dispatch, and semantic view projection with **zero audio, MIDI, GPU, or direct OS filesystem dependencies**:

- **Minimal pure `Cargo.toml` contract (`crates/app/Cargo.toml`):** Depends strictly on `anyhow`, `cadence-core`, `cadence-formats` (feature-gated `rbs`), `serde`, and `serde_json` (plus `hound` and `tempfile` for dev tests). Direct `std::fs`, `std::env`, or `File::` calls inside `crates/app/src/` are forbidden and verified by integration tests.
- **`HostIo` abstraction (`crates/app/src/host_io.rs`):** All path queries, bounded reads, bounded directory scans, atomic writes, `UserConfig` persistence, `PresetCatalog` / `SampleLibrary` discovery, filter groove loading, portable bundle export, sample decoding, and take-journal sinks route through `Arc<dyn HostIo>`.
  - `CoreHostIo` delegates to `cadence-core::store` in production binaries.
  - `MemoryHostIo` provides a 100% pure in-memory virtual filesystem and `MemoryJournalSink` for deterministic, disk-free testing.
- **Pure `Outcome` intents (`crates/app/src/lib.rs`):** Mutating operations (`App::apply`, `App::handle_key`, `App::handle_midi`) return an `Outcome` value describing required host side effects (`changed`, `samples_changed`, `project_boundary`, `transport`, `rack_audition`, `audition_instrument`, `live_notes_on`/`off`, `preview_sample`, `stop_audition`, `clear_mixer_meters`, `export`, `bounce`, `inspection`, `quit`, `midi_feedback`, `midi_connect`, `midi_rescan`, `audio_reconfigure`, `audio_input_reconfigure`, `audio_restart`, `audio_rescan`, `recording_command`, `file_dialog`).
- **Single-point parameter & visual math:**
  - All `ParamAddress` (`Rack`, `Zone`, `Module`, `Cable`, `Channel`, `Send`, `Effect`, `Macro`, `Node`, `Lane`, `Song`, `Section`) resolution, parsing, formatting, and nudging routes through `crates/app/src/param_ops.rs` composing `cadence_core::rack::*`, `cadence_core::params::*`, and `cadence_core::dsp::*`.
  - All modulated parameter, Macro, Section/Instance pinned value, and `LiveValue` readouts across every deck resolve through `crates/app/src/view/live_params.rs`, mirroring the exact compiler precedence at smooth sub-step `live_query_time`.
  - **The cursor's selection is drawn whole.** In Arrange Placements the block under the cursor is highlighted for its full length (a song placement, or a section's block in the instance under the cursor, with the same block in the section's other instances drawn as linked), and the section band the cursor is in is outlined. The single-bar cursor cell is drawn only where the cursor is on no block. Overview, Roll, and the Pattern deck highlight the selected note for its full length.
  - **Sheet projection & proportional meter rulers:** Arrange draws what `Project::sheets()` says is heard over proportional `BarMap` bar spans (`ArrangeBarView` with meter-change badges and compound `/8` beat grouping): a section's item as a block carrying the section sign (`§`) under its band, an instance's own override with the double dagger (`‡`), explicit `Item::Silence` blocks masking lower sheets, and a song placement only where no higher sheet covers it. `App::block(id)` is the single read: the placement as it lies on the song, with its `Home` (`Song`, `Section`, or `Instance`) and clock as written. `App::put_placement` and `App::put_placement_clock` are the single write, so move, resize, lane move, duplicate, delete, paste, node replacement, Placement deck rows, `Action::UpdatePlacement`, and placement-local exceptions share one code path across all three sheets: edits on a section block reach every instance (reflected in the Placement deck title, e.g. `every Verse`), while edits on an instance override change that instance only. Blocks remain bounded inside their section span, stepping phase through `Home::phases()` (`Song`/`Restart` on the song; `Section` first for a section block). Keep writes a kept override onto the song where the song plays the lane and into the instance's own overrides where a section plays it (`lift_kept_under_sections`), for direct keep, growing keep, and kept take ranges alike. `Action::CaptureSection`, `Action::DetachSection`, `Action::OwnSectionBlock`, `Action::RevertSectionBlock`, and `Action::SilenceLane` (also in the Action Palette `:`) move bars between sheets cleanly without unexpected silent shifts.
  - **Live values (`Change::LiveValue`):** A control driven by an automation curve is ridden rather than overwritten in the song: adjusting it in `Mode::Edit`, entering an exact value, or turning its MIDI knob sets a **live value** (`Change::LiveValue`, folded by `PerformanceState::apply` for live playback and take replay alike) that is heard immediately in place of the curve without bumping the song revision. `App::driven_value_at` is the single resolver, so dials, control rows (`LIVE` pill), the Signal Graph (`M1·LIVE`), and the top bar (`◆ n LIVE VALUES`) agree with the compiler.

---

## 2. GPU Presentation Pipeline (`FrameView` → `DisplayList` → `wgpu`)

### Semantic View Projection (`crates/app/src/view/mod.rs`)

`App::frame_view(&self, snapshot: &AudioSnapshot, audio_status: &str) -> FrameView` produces an immutable, frontend-neutral snapshot of the frame:

```text
FrameView
├── chrome: ChromeView         (theme, title, dirty, transport, bpm, time_signature, key/scale,
│                               song_context, live timing, take_armed/take_recording/take_capped,
│                               recording_phase/badge, input meters, overrides/pending/staged,
│                               MIDI/Macro/live_values badges, peak L/R, master_hot/clipped,
│                               mode_name, mode_kind, pending_key_count, hints, status, trail)
├── zoomed: bool
├── focused: Spot
├── decks: Vec<DeckSlot>       (ordered visible decks with DeckView payload)
├── jam_hud: Option<JamHudView>
├── lane_layer: Option<LaneLayerView>
└── overlay: Option<OverlayView>
```

### Ordered `DisplayList`, App Icon & WGSL Pipelines (`crates/gui/src/{display.rs,gpu/mod.rs,icon.rs}`)

`cadence-gui` transforms `(&FrameView, &Theme)` into a logical-pixel `DisplayList` (scaled seamlessly to physical pixels on upload), split into `base: DisplayLayer` (decks & chrome) and `overlay: DisplayLayer` (modal overlays strictly above base text):

- **Single ordered painter's pass:** Both `QuadInstance`s (rounded/gradient/bordered/hatched SDF rectangles) and `CurveVertex` geometry (anti-aliased waveforms, filter/EQ frequency curves, Bezier Signal Graph, Composition Graph & Patchbay cables, filled ADSR/Hold-Decay/reverb envelopes) emit into one `Vec<DrawCmd>` (`DrawCmd::Quads(DrawBatch)` | `DrawCmd::Curves(DrawBatch)`), coalescing adjacent same-kind, same-clip batches while preserving exact back-to-front draw order.
- **Shared multi-column cable-graph SPOT (`crates/gui/src/decks/cable_graph.rs`):** One reusable renderer powers the Project Signal Graph (`gG`, `decks/graph.rs`), the Composition Graph (`gG` → `v`, `decks/composition.rs`), and the Eurorack Instrument Deck `Patchbay` tab (`decks/instrument/`), sharing column layout, node cards, arc-length-dashed feedback Bezier curves (flagged with ASCII `"z-1"` for JetBrains Mono glyph compatibility), selected-cable halos/ringed jacks, collision-free midpoint pill badges, and upstream/downstream path illumination.
- **Balanced scissor clipping:** Every container clip pairs `push_clip(rect)` with `pop_clip()`; `begin_overlay()` resets the clip stack to the full viewport.
- **Embedded cross-platform app icon (`crates/gui/src/icon.rs`):** Embeds the canonical 256×256 PNG derived from `assets/icons/cadence.svg`, attaching `winit::window::Icon` (+ Windows taskbar icon) on window creation and setting macOS `NSApplication::setApplicationIconImage` on startup so unbundled terminal runs show the Cadence Dock/Cmd-Tab icon.
- **3-stage `wgpu` + `glyphon` renderer (`Rgba16Float` HDR target):**
  1. **Main + Selective Emissive MRT pass:** `sdf_quad.wgsl` + `scope.wgsl` write both main color and selective emissive channels (playhead, active notes, focused/active deck borders, scopes, clip indicators).
  2. **Half-resolution separable Gaussian bloom:** `bloom.wgsl` applies a 2-pass phosphor bloom scaled by `theme.glow.bloom_strength`.
  3. **Additive composite + hermetic HiDPI typography:** `glyphon` composites razor-sharp text via a hermetic `FontSystem` (`create_embedded_font_system`) backed **exclusively** by the 2 embedded `JetBrains Mono` faces—**Regular (weight 400)** and **Bold (weight 700)**—with zero OS font scanning or proportional fallback, **programming ligatures disabled** (`calt`/`liga`/`clig`/`dlig` via `no_ligatures_features()`, ensuring hints like `-/=`, `!=`, `->`, and `</>` always shape as literal separate monospace glyphs), and a generation-swept `TextBufferCache` (`TEXT_CACHE_EVICT_AGE = 120`, `TEXT_CACHE_TRIM_INTERVAL = 60`, `TEXT_CACHE_SOFT_CAP = 2048`).

### Semantic Theme System (`crates/gui/src/{theme.rs,chrome.rs}`)

**Zero hardcoded hex/RGBA colors are permitted outside `crates/gui/src/theme.rs`.** Every deck, chrome bar, visualizer, and overlay queries `&Theme`:

- Token groups: `SurfaceTokens`, `BorderTokens`, `TextTokens`, `AccentTokens` (`focus`, `edit`, `jam`, `routing`, `playhead`, `warning_key`, `modulation`, `alert`, `override_bar`, `audition`), `MeterTokens` (`low`, `mid`, `high`, `hot`, `clip`, `pre_fader`, `zero_db`, `gr`, `track_bg`, `hold_tick`), `tracks: [Color; 8]`, `RadiusTokens`, `GlowTokens`, and `FontTokens`.
- **Deck framing (`draw_deck_frame`):** Focused decks display the crisp cyan focus border (`theme.accent.focus`, `UiModeKind::Normal`); `Mode::Edit` and `Mode::Insert` display the warm amber edit border (`theme.accent.edit`, `UiModeKind::Edit`); `Mode::Jam` displays the glowing violet border (`theme.accent.jam`, `UiModeKind::Jam`) and floating Jam HUD.
- **3 Built-in Themes (`ThemeId`):** `Cadence Dark` (default slate + phosphor), `Midnight Neon` (deep obsidian + high-bloom stage contrast), and `Studio Light` (daylight high-contrast slate).

---

## 3. Modal Keybinding Grammar & Input Pipeline (`crates/app/src/keymap.rs`, `crates/app/src/input/`)

Cadence is strictly keyboard-driven, modal, and conflict-checked. `Mode::Normal` is 100% mutation-safe for navigation, `Mode::Edit` (`e` … `Esc`) owns all zero-modifier home-row sculpting across decks and modals, `Alt` is 100% dedicated to live performance in every mode, and `:` / `Ctrl+Shift+p` opens the fuzzy Action Palette.

### 3A. Mode Inventory

| Mode | Trigger | Role |
| --- | --- | --- |
| **`Normal`** | Default (`Esc` returns) | 100% mutation-safe navigation (`h/j/k/l`, Arrows, `H/L` tabs/chips/sections/pages, `{`/`}` bars, `w`/`b` groups/events) plus explicit structural action verbs (`a`, `d`, `r`, `x`/`X`, `f`, `F`, `o`, `m`, `s`, `n`, `Enter`, `&`/`gl`). Never alters scalar values, notes, or placements while browsing. |
| **`Edit`** | `e` on any editable deck (`Esc` returns to `Normal`) | Live home-row sculpting with coalesced single-gesture undo: `h`/`l` fine (`H`/`L` coarse) adjusts scalars/gates/positions/offsets, `j`/`k` walks rows (or adjusts pitch/value/lane on 2D canvases), `J`/`K` reorders rows (or octave on Notes), `Backspace` resets to default / releases live value / re-inherits step, `Enter` opens exact `ValueInput` (returning to `Edit`), while `Space`, `u`/`U`, `;`, `'`, `A`, `M`, `R`, and `Alt` live performance stay active. Also used as a browse-vs-edit sub-mode (`e` … `Esc`) inside `Settings`, `SongProperties`, and `FileHub::Export`. |
| **`Insert`** | `i` on editable Pattern Notes (`Esc` returns) | Piano step entry (`zsxdcvgbhnjm,` + `Shift` accents, `1–8` scale degrees, `<`/`>` octave, `.` rest, `Left`/`Right` step cursor). |
| **`Jam`** | `gj` / `Ctrl+Shift+j` | Floating performance keyboard HUD (top-row lanes `q–p` + `1–9`, number-row sections `1–0`, bottom-row 13-key chromatic piano `z–,`, `<`/`>` octave, `Tab`/`Shift+Tab` bank). |
| **`ValueInput`** | `Enter` on any scalar control, or Palette `"Set Note Sub-Step Offset"` | Exact number/unit/time-signature (`N/D`)/sub-step fraction (`1/3`, `3/4`)/text entry with instant validation and formatted preview. |
| **Overlays & Browsers** | `:` / `Ctrl+Shift+<key>`, `/`, `?`, `n`, `P`, `B`, `g`/`t`/`z`/`v` | Fuzzy Action Palette, File Hub, Preset/Groove/Sample Browsers, Song Properties, Settings, Workflows, Pickers, Help, Inspect, Confirm, Prefix HUDs. |

### 3B. Deterministic Routing Order (`crates/app/src/input/route.rs`)

Every keyboard event (`KeyEvent`) passes through `App::handle_key` (or `App::handle_script_key`) in one strict priority order:

```text
KeyEvent
  1. Normalize shifted char; on Press break undo coalescing & MIDI CC rec gesture
  2. KeyEventKind::Release -> release matching held computer-keyboard notes (live_notes_off)
  3. KeyCode::Home         -> clear count, Action::Stop (non-repeat)
  4. Active lane_layer HUD -> intercept launch slot digit (1..9) or toggle lane across ALL modes;
                              any other key closes the layer and falls through
  5. Universal Alt Layer   -> 100% dedicated to live performance in every mode (`input/alt.rs`):
                              Alt+Enter (stage/fire), Alt+1..0 (sections), Alt+q..p (lane layer),
                              Alt+m/M (mute/unmute all), Alt+s/S (solo/clear all),
                              Alt+x/X (release/release all), Alt+c/C (keep/keep all);
                              all other Alt chords are ignored cleanly (never leak)
  6. Global Ctrl Chords    -> declarative `CHORD_BINDINGS` resolved by `ChordContext`:
                              Ctrl+c (Cancel/Quit), Ctrl+Shift+j (Toggle Jam),
                              Ctrl+=/+/−/0 (zoom), Ctrl+Shift+<modal> (all modals + Redo),
                              Ctrl+<deck> (all 10 docked decks), Ctrl+s Save,
                              Ctrl+z/Ctrl+r Undo/Redo, Ctrl+w Window prefix
  7. Modal forms & popups  -> Create, Workflow, Browser, PresetBrowser, GrooveBrowser,
                              SongProperties, Palette, FileHub, Pick, Authoring,
                              ValueInput, Interpolation, ArrangeViews, ArrangementInspect
  8. Unbound Ctrl guard    -> swallows unbound Ctrl+<key> outside Ctrl+u text-clear fields
  9. Jam & Stage modes     -> Mode::Jam (Alt layer locked on + z–, piano HUD + </> octave + Tab bank)
                              Mode::Stage (Enter/S fire staged batch, x discard, Esc keep staging)
 10. Esc unwinding         -> cancel MIDI Learn -> clear count -> discard staging -> clear Take marks
                              -> exit Search / Help search / Settings edit / Mode::Edit
                              -> resume Jam/Edit from Help/Inspect/Tutorial -> unwind trail (`back`)
 11. Prefix / overlay /    -> Search (/), Transport (t), Window (z), Go (g), Help (?),
     Edit / Insert / Normal   Settings (g,), Inspect/Assets, Tutorial, Confirm,
                              Edit (e), Insert (i), Normal
```

### 3C. Declarative Conflict-Checked Keymap (`crates/app/src/keymap.rs`)

All mode, chord, prefix, and overlay bindings live in declarative compile-time tables rather than scattered match ladders:

- **`NORMAL_BINDINGS` & `EDIT_BINDINGS`:** Scoped by `NormalScope` (26 distinct deck/view scopes) and `ScopeSet` (`Exact` specificity `3` > group set `2` > `Global` `1`). Exhaustive unit tests verify zero same-specificity collisions across every `(NormalScope, KeyCode)` and zero unbound verb variants, and enforce that `Normal` never binds `,`/`.`/`<`/`>` sculpting while binding `e` to `EnterEdit` and `&` to `OpenLinksMenu` everywhere.
- **`CHORD_BINDINGS`:** Resolved by `(ChordContext, ChordMod::{Ctrl, CtrlShift, CtrlAny}, KeyCode)` with zero same-context collisions.
- **Prefix & Overlay tables:** `GO_PREFIX_BINDINGS`, `TRANSPORT_PREFIX_BINDINGS`, `WINDOW_PREFIX_BINDINGS`, `ARRANGE_VIEWS_PREFIX_BINDINGS` (shared between dispatch and `App::hints()`), plus `HELP_BINDINGS`, `SETTINGS_BINDINGS`, `SONG_PROPS_BINDINGS`, `CONFIRM_BINDINGS`, `INSPECT_BINDINGS`, `TUTORIAL_BINDINGS`, `FILE_HUB_SAVE_BINDINGS`, and `FILE_HUB_EXPORT_BINDINGS` (with `OverlaySubMode::{Browse, Edit}` for modals supporting `e` … `Esc` value editing).

| Interaction Axis | Keys | Behavior & Safety Invariant |
| --- | --- | --- |
| **Navigate (`Normal`)** | `h j k l` / Arrows · `H L` · `{ }` · `w b` · `0 $ G` · `PgUp PgDn` | Pure spatial cursor, tab/chip/section/bar, and group/event navigation matching visual screen axes. **Never mutates.** Bare `h`/`l` is strictly a no-op on 1-axis vertical inspector decks. |
| **Sculpt & Reorder (`Edit`)** | `e` … `Esc`: `h l` / `H L` · `j k` / `J K` · `, .` / `< >` · `Backspace` | Zero-modifier home-row sculpting along screen axes (turn knob, push fader, move/resize placement, sculpt pitch/gate/vel/sub-steps, slide breakpoint, reorder inserts/zones/pins/chain/lanes, reset to default). Key-repeat enabled with coalesced single-gesture undo (`u` / `Ctrl+z`). |
| **Exact Entry (`ValueInput`)** | `Enter` on scalar control (or Palette `"Set Note Sub-Step Offset"`) | Exact numeric, unit, time-signature (`N/D`), or sub-step fraction (`1/3`, `3/4`) input with instant validation; returns to `Edit` when invoked from `Edit`. |
| **Live Performance (`Alt`)** | `Alt+1..0` · `Alt+q..p` · `Alt+m/M` · `Alt+s/S` · `Alt+x/X` · `Alt+c/C` · `Alt+Enter` | Universal live performance layer available in every mode without ever colliding with editing or navigation. |

### 3D. Global Modifier & Prefix Boundaries

No individual deck may shadow any global prefix, performance key, or `Ctrl` shortcut in this section. In native `winit`, `physical_fallback` keeps `Ctrl+i` and `Ctrl+m` distinct from `Tab` and `Enter`, and on macOS `Cmd+=/−/0` maps onto the `Ctrl` zoom chords.

#### All 10 Docked Decks (`Ctrl+<letter>`, zero Shift)

| Deck | `g` Prefix | Direct `Ctrl` |
| --- | --- | --- |
| **Arrange** | `ga` | **`Ctrl+a`** |
| **Pattern** | `gp` | **`Ctrl+p`** |
| **Sample / Waveform** | `gw` *(also `W` from Rack)* | — |
| **Bank** | `gb` | **`Ctrl+b`** |
| **Mixer** | `gm` | **`Ctrl+m`** |
| **Instrument Rack** | `gi` | **`Ctrl+i`** |
| **Macros** | `gk` | **`Ctrl+k`** |
| **Take** | `gt` | **`Ctrl+t`** |
| **Signal / Composition Graph** | `gG` | **`Ctrl+g`** |
| **Devices (`Audio \| MIDI`)** | `gd` *(preserves active tab; `H`/`L` switches `Audio ↔ MIDI`)* | **`Ctrl+d`** |
| **Output Monitor** *(toggle)* | `go` | **`Ctrl+o`** |

#### All Modals & Overlays (`Ctrl+Shift+<key>`, always Shift)

| Modal / Overlay | Direct / `g` Prefix | `Ctrl+Shift` Chord |
| --- | --- | --- |
| **Action Palette** | `:` | **`Ctrl+Shift+p`** *(works in Normal, Edit & Jam)* |
| **Jam** *(modal floating overlay)* | `gj` | **`Ctrl+Shift+j`** *(toggles Jam ON and OFF even inside Jam)* |
| **File Hub** | `gf` | **`Ctrl+Shift+f`** |
| **File Hub: Quick Open** | `gf` (tab 1) | **`Ctrl+Shift+o`** |
| **File Hub: Browse Files** | `gf` (tab 2) | `:` → *Browse Files* |
| **File Hub: Save As / Bundle** | `gf` (tab 3) | **`Ctrl+Shift+s`** |
| **File Hub: Export Audio** | `gf` (tab 5) | **`Ctrl+Shift+e`** |
| **Song Properties / Info** | `gP` | **`Ctrl+Shift+i`** |
| **Settings** | `g,` | **`Ctrl+Shift+,`** *(plus `Ctrl+,` alias)* |
| **Sample Browser** | `B` / `gS` | **`Ctrl+Shift+b`** |
| **Create New Object Menu** | `n` | **`Ctrl+Shift+n`** |
| **Help** | `?` | **`Ctrl+Shift+/`** *(i.e. `Ctrl+?`)* |

#### Core CUA & Window Shortcuts

| Chord | Scope | Behavior |
| --- | --- | --- |
| `Ctrl+s` | Normal / Edit *(also Settings / Devices / Take)* | Save immediately (opens File Hub Save tab only if untitled; saves config in Settings/Devices, Take in Take deck) |
| `Ctrl+z` / `Ctrl+Shift+z` *(+ `Ctrl+r`)* | Normal / Edit / Song Properties | Undo / Redo *(alongside `u` / `U`)* |
| `Ctrl+c` | Any mode | Cancel overlay/input back to Normal (restoring preview browsers); in Normal opens Quit confirm |
| `Ctrl+w` | Normal / Edit | Window / Deck prefix (`Mode::Window`, alias of `z`) |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | Normal / Edit / Insert | Horizontal zoom in / out / reset *(when Arrange, Pattern, or Sample focused)* |
| `Ctrl+u` | Text inputs / Search | Clear active input buffer |

#### `Alt` — 100% Dedicated Live Performance Layer (`crates/app/src/input/alt.rs`)

| Chord | Scope | Behavior |
| --- | --- | --- |
| `Alt+1..0` | Any mode (non-repeat) | Section jump 1–10 in current bank (or stage jump) |
| `Alt+q..p` | Any mode (non-repeat) | Open lane layer HUD for bank lanes 1–10 (`1..9` launches slot, repeat letter toggles lane) |
| `Alt+m` / `Alt+M` | Any mode (non-repeat) | Mute focused lane (or Mixer channel) / Unmute all lanes |
| `Alt+s` / `Alt+S` | Any mode (non-repeat) | Solo focused lane (or non-Master Mixer channel) / Clear all solos |
| `Alt+x` / `Alt+X` | Any mode (non-repeat) | Release focused lane / Release all lanes |
| `Alt+c` / `Alt+C` | Any mode (non-repeat) | Keep focused override (or Take selection on Take deck) / Keep all overrides |
| `Alt+Enter` | Any mode (non-repeat) | Toggle / fire Staging (`Mode::Stage`) |

#### Global Normal Keys & Prefixes

| Key | Behavior |
| --- | --- |
| `g` | Go prefix: `ga` Arrange · `gp` Pattern · `gw` Sample/Wave · `gb` Bank · `gm` Mixer · `gi` Instrument · `gk` Macros · `gG` Graph · `gd` Devices (`Audio \| MIDI`) · `gt` Take · `go` Output · `gj` Jam · `gf` File Hub · `gl` Links · `gP` Song Properties · `g,` Settings · `gS` Sample Browser · `gs` Follow Source / Node Def · `gg` Start · `ge` End |
| `t` | Transport prefix: `tf` Follow · `tg` Cue bar · `tl` Loop section · `tx` Clear loop · `tX` Cancel pending · `ts` Stop · `te` End rule · `tr` Take arm · `tR` Restart loop · **`ta` Toggle 24-bit audio record · `tA` Record Audio dialog · `ti` Cycle input monitor (`Off\|Auto\|On`)** · `tc` Cue · `tp` Cue & play · `tb` Bounce dialog · `tq` Launch quantize · `tQ` Cycle boundary · `tE` Edit timing · `tC` Clear all clipped meters |
| `z` | Window prefix: `zw`/`Tab` cycle · `zz` zoom deck · `zp` pin · `zx` close · `zo` only · `zh/j/k/l` directional focus · `z=/z-/z0` timeline zoom · `z1..4` layout presets |
| `:` / `/` / `?` | Fuzzy Action Palette / Bank Material search / Help |
| `e` / `&` | Enter `Mode::Edit` (or edit cable in Signal Graph) / Open Macro & Modulation Links menu (alias `gl`) |
| `Space` / `Home` | Play / Pause · Stop & rewind |
| `u` / `U` | Pop staged change or Undo / Redo |
| `S` / `M` / `R` | Stage toggle/fire · MIDI Learn · MIDI Record |
| `n` / `B` / `\` / `'` | Global Create menu / Sample Browser / Toggle song loop / Arm From-Here fork |
| `;` | Repeat last single-step pattern edit |
| `Tab` / `BackTab` | Cycle focus across open decks forward / backward |
| `0` / `$` / `G` / `End` | Start / end of the deck's active focused list or timeline *(never leaks to hidden cursors)* |
| `PgUp` / `PgDn` | Page along the deck's primary scrollable axis |
| `Esc` | Cancel MIDI Learn → clear count → discard staging → clear Take marks → exit `Edit` / `Insert` / search → `back()` (stop audition / deselect cable / unzoom / pop trail) |
| `Backspace` | Cancel pending timeline jump else `back()` *(in `Mode::Edit`: reset focused value / release live value / re-inherit step)* |

### 3E. Canonical Action Verbs

| Key | Intent | Scope |
| --- | --- | --- |
| **`Enter`** | Primary action: open / drill-down on links & containers · launch on Bank Launchpad (`Shift+Enter` immediate) · toggle on booleans & Rhythm · open exact `ValueInput` on scalars | Every deck |
| **`e`** | Enter `Mode::Edit` (home-row zero-modifier sculpting) · edit cable in Signal Graph · enter edit sub-mode in `Settings` / `SongProperties` / `FileHub::Export` | Every editable deck & modal |
| **`&`** *(or `gl`)* | Inspect & edit Macro, Modulation, and Control Links | Any focused parameter across Rack (`Panel`/`Patchbay`/`Zones`), `Detail::Channel`, `Detail::Effect`, `Detail::Lane`, `Detail::Placement`, `Mixer`, `Macros`, and `Pattern` Values |
| **`a`** | Contextual Add (item into current deck/list) | Rack Panel/Patchbay (Add Module), Zones (Add Zone picker), Macros (Add Binding), Bank Launchpad (Add launchable slot / lane), Settings (Add Dir), Devices/MIDI (Add Mapping), Mixer/Channel (Add Channel/Effect/Send/Duck picker), Signal Graph (Add connection picker) |
| **`A`** | Universal Audition / Preview | Pattern, `Detail::Lane`, `Detail::Placement`, Bank Launchpad, Bank Material, Sample, Rack (all 3 tabs), PresetBrowser, SampleBrowser, Pickers |
| **`x`** | Remove / unlink / release focused child item | Arrange (release override else remove placement), Notes (delete voice), Values (delete point), Panel (remove module), Patchbay (disconnect cable else remove module), Zones (delete zone), Mixer/Channel (remove Insert/Send/Duck), `Detail::Placement`/`Detail::Lane` `CHAIN` row (unwrap transform), Composition Graph (`Edit`: unwrap transform), Macros (unbind binding), Signal Graph (unlink cable), Bank Launchpad (release lane), MIDI (delete user mapping), Settings (remove dir), Take (clear marks) |
| **`X`** | Delete whole entity / clear container (`Mode::Confirm` for entities) | Channel, Instrument, Effect, Node, Lane, Section, Notes (clear step), Macro slot, Signal Graph (unlink all), Bank Launchpad (drop launch slot), Sample (clear slices), Take (discard), MIDI (clear all user mappings) |
| **`r`** | Rename / edit metadata | Instrument, Module, Quick Pin, Zone, Channel, Effect, Node (incl. literal length/mode), Placement (replace node), Lane, Section, Duck, Macro slot, Sample slice, Composition Graph node, Devices (`r` rescans audio/MIDI ports) |
| **`d`** | Derive / wrap / duplicate (non-destructive) | Pattern (wrap/derive transform), `Detail::Placement` & `Detail::Lane` (wrap transform at `ChainSite`), Composition Graph (wrap transform), Zones (duplicate zone), Arrange (duplicate placement), Mixer/Channel/Signal Graph (Add Duck) |
| **`b`** | Bypass / jump prev group | Bypass transform on `Detail::Placement`/`Detail::Lane` `CHAIN` rows or Insert on `Mixer`/`Detail::Channel`; jumps previous control group/event everywhere else |
| **`m`** | Mute / Bypass / Mode toggle | Lane Mute (Arrange, Bank Launch), Channel Mute (Mixer, Channel), Effect Bypass (`Detail::Effect`), Values `Hold ↔ Ramp` toggle (`Edit`), Notes step rest/active toggle (`Edit`), Sample loop mode (`Edit`) |
| **`s`** | Solo / Subdivide / Split / Silence | Lane Solo (Arrange, Bank Launch), Channel Solo (Mixer, Channel); in `Edit`: Notes subdivide (`1→2→3→4→1`), Arrange silence lane (`SilenceLane`), Sample split slice |
| **`y` / `p` / `P`** | Clipboard *(Arrange Placements & Pattern only)* · Rack Pin (`p` on Rack) · Preset / Groove Browser (`P` on Rack / Filter) | Save Preset/Groove lives inside the `P` browser and `gf` Save tab; never leaks Paste errors onto non-clipboard decks |
| **`v`** | View / Visual / Move FX / Vary / Voice | Arrange views prefix (`vp`/`vo`/`vr`), Bank `Launch ↔ Material`, Graph `Signal ↔ Composition`, Take visual range, Move Effect (`Detail::Channel`/`Effect`/Mixer Insert), `Detail::Placement` vary node, Sample zero-crossing snap, Macros/MIDI invert, Notes `Edit` (`v`/`V` cycle focused voice/sub-step hit) |
| **`f` / `F`** | Fork / Fold / Freeze / Add FX | Pattern & Placement fork (`f`), Filter groove fork (`f`), Arrange fold/unfold shared-instrument lanes (`f`), Mixer/Channel Add Effect (`f`), Pattern freeze to literal (`F`) |
| **`o`** | Open detail / local scope / route output / stack chord | Mixer → `Detail::Channel`; Placement → local exceptions scope (`EditScope::Placement`); Arrange `Edit` → toggle section/instance ownership; Rack/Signal Graph → route output; Pattern Notes `Edit` → stack chord voice (`O` adds sub-step hit); Take → load take file |
| **`i`** | Step Insert *(Pattern Notes only)* | Enters piano-keyboard `Mode::Insert` |
| **`C`** | Clear clipped meter *(Mixer / Channel / Output)* · Cable exact amount *(Patchbay)* | Pairs with `tC` (clear all clips) |

---

## 4. Deck Layout Engine, Visual Alignments & Deck-by-Deck Contract

### 4A. Pure Layout Model (`crates/app/src/layout.rs`, `crates/app/src/decks.rs`)

`Layout` stores `pinned: Vec<Deck>`, `working: Option<Deck>`, `focus: Spot::{Pinned(usize), Working}`, and `zoomed: bool`. Every workspace and focus query (`workspace()`, `focus()`, `focused_canvas()`, `focused_deck_kind()`) is derived purely from `self.layout` with zero shadow state.

- **Deck shapes (`Shape`):** `Wide` decks (`Arrange`, `Output`, `Take`, `Graph`, `Midi` [Devices], `Macros`) stack horizontally; `Tall` decks (`Bank`, `Mixer`) dock along the right column; `Block` decks (`Pattern`, `Sample`, and object decks) adapt to available slots.
- **Working-deck selection tracking:** While another deck holds focus, an unpinned working deck automatically retargets to follow the current selection; pinning (`zp`) locks a deck's target indefinitely.
- **Navigation trail:** Navigating via `g<key>` / `Ctrl+<key>` or `Enter` records a `Navigation` snapshot on `back` (up to `32` entries) so `Esc` unwinds cleanly without affecting musical undo.

### 4B. Six Visual-Axis Deck Layout Alignments

Six deck layout alignments guarantee every navigation key in `Normal` and every sculpting key in `Edit` matches the screen 1:1:

1. **Uniform control lists (`crates/gui/src/decks/object.rs`, `crates/app/src/controls.rs`):** `j`/`k` walks rows and `w`/`b` jumps groups on every control list regardless of 1-column or 2-column visual flow; bare `h`/`l` never mutates in `Normal` and adjusts scalars left/right in `Edit`.
2. **Rack `Zones` horizontal Zone strip (`crates/gui/src/decks/instrument/zones.rs`):** Renders a scrollable horizontal Zone pill strip at the top of `Zones` (matching `Panel`'s module strip) so `h`/`l` selects zones left-to-right in `Normal`, `j`/`k` walks Zone/Voice/Rack controls below, and `J`/`K` in `Edit` reorders zones.
3. **Bank `Launch` (`BankMode::Launch`) row-oriented layout (`crates/gui/src/decks/bank.rs`):** Renders Lanes as rows (`j`/`k`) and each Lane's launchable nodes as horizontal cards/pills left-to-right (`h`/`l`, scrolling across up to `MAX_LANE_LAUNCHABLES = 32` slots in 9-slot windows) in both unzoomed and zoomed (`zz`) views, matching Arrange with zero zoomed transpose.
4. **Mixer smooth console bank, pinned Master & fixed-height detail stack (`crates/gui/src/decks/mixer.rs`):** Renders uniform-width channel strips (`88–112 px`) in a smoothly sliding horizontal bank (`h`/`l` slides 1 strip at a time with 1-strip lookahead scrolloff when `>= 4` bank strips fit; `H`/`L` and `PgUp`/`PgDn` jump a bank width) with `Master` permanently pinned on the right behind a console divider and `<`/`>` overflow rails showing hidden strip counts. Below the strips, the selected channel's `FX`, `SND`, `OUT`, and `DUCK` slots render in a fixed-height scrollable vertical stack sized strictly from deck height (`2–6` rows) so switching channels never shifts faders vertically (omitting unfocusable `OUT → Master` on `Return` and `Master` channels).
5. **Macros 1D horizontal dial strip + scrollable Bindings (`crates/gui/src/decks/macros.rs`):** Keeps `M1–M8` in a single horizontal strip across all pane widths and scrolls the vertical Bindings table around the focused row.
6. **Devices (`Audio | MIDI`) navigable inspector rows (`crates/gui/src/decks/midi.rs`):** Renders `Audio` tab rows (`AUDIO INTERFACE`, `AUDIO INPUT & RECORDING`, `ENGINE & RECOVERY` — 11 typed `AudioDeckRow`s) and `MIDI` tab rows (`DEVICE & PROFILE` — 5 typed `MidiDeckRow`s: `IN`, `OUT`, `Profile`, `Pads`, `Pickup` — directly above `MAPPINGS`) as standard vertical inspector rows with `H`/`L` switching tabs, keeping global `t`, `i`, and `Backspace` unshadowed.

### 4C. All 12 Primary Deck Surfaces

`DeckKind` defines 15 targetable deck kinds projected into 12 visual surfaces (`Placement`, `Lane`, and `Channel` share the unified `ObjectDeckView`):

| # | Deck | Jump | `DeckView` | Role & Key Capabilities |
| --- | --- | --- | --- | --- |
| 1 | **Arrange** | `ga` / `Ctrl+a` | `Arrange` | Placements (`vp`), Evaluated Overview (`vo`), Evaluated Lane Roll (`vr`), proportional `BarMap` bar rulers with meter-change badges & compound `/8` beat grouping, live override rows, pending/staged badges, sections (`H`/`L`, `w`/`b`), `§` section blocks, `‡` instance overrides, `Item::Silence`, Event Provenance (`Enter`). Adjacent lanes sharing an instrument (`Project::lanes_share_an_instrument`) are joined by a gutter bracket (`f` toggles fold). |
| 2 | **Bank** | `gb` / `Ctrl+b` | `Bank` | Row-oriented Launchpad (`BankMode::Launch`) & searchable `BankMode::Material` node/section library (`v` toggles); each Material row shows `NodeBody::summary`, live pointer count badge (`×N`), and `unused` when pointer count is zero. Replace and rebind pickers order nodes by relation (`Project::derives_from`). |
| 3 | **Pattern** | `gp` / `Ctrl+p` | `Pattern` | 2D polyphonic voice-sorted piano roll + interactive sub-step editing (`O` add sub-step hit, `s` subdivide `1→2→3→4→1`, `(`/`)` musical grid snap, `n`/`N` `±0.05` micro-nudge, `v`/`V` cycle focused voice/sub-step hit, Palette `"Set Note Sub-Step Offset"`), per-event probability (`p`/`P`) & retrigger (`t`/`T`), `i` Step Insert, meter-aware bar grid (`steps_per_bar`/`steps_per_beat`), Rhythm matrix, `Values` Hold/Ramp curve editor, `Variation` & `Apply` source chips (`H`/`L`, `gs`/`Enter`) and inline parameter nudging. |
| 4 | **Sample** | `gw` / Rack `W` | `Sample` | Dedicated zoomable Waveform, Slicer & Live Input Recording Monitor deck (`1.0×..128×`, overview minimap, time ruler, `[`/`]` crop & `{`/`}` loop overlays, zero-crossing snap `v`, manual `s` / transient `d` / grid `D` slicing, offline WAV edit picker `E` [`Trim`, `Normalize`, `Reverse`, `Fade In`, `Fade Out`] + `T`/`N`, active-slice audition `A`, one-step `K` Slice→Rack Kit + Node, lossless `W` RIFF `inst`/`smpl`/`cue `/`labl` WAV write-back). |
| 5 | **Mixer** | `gm` / `Ctrl+m` | `Mixer` | 32-bit float console (`Audio`, `Group`, `Return`, `Master`), `-60..+6 dB` faders with `0 dB` hairline, pre-fader ticks, `HOT`/`!CLIP`, `CMP`/`LIM` GR bars, vertical detail slots (`Fader`/`Pan`/`Inserts`/`Sends`/`Output`/`Duck`), `o` Channel deck. |
| 6 | **Macros** | `gk` / `Ctrl+k` | `Macros` | All 8 Project Macros (`M1..M8`) in 1 horizontal strip + scrollable Bindings across Sound and Score `ParamAddress`es, automated sweeps, native-unit spans, inverted badges, MIDI CC badges. |
| 7 | **Devices (`Audio \| MIDI`)** | `gd` / `Ctrl+d` | `Midi` | Two-tab hardware deck (`H`/`L` switches **`Audio`** ↔ **`MIDI`**): `Audio` configures output/input device, sample rate, buffer size, cue out, input mode (`Stereo \| Left \| Right`), input monitor (`Off \| Auto \| On`), latency trim (`-250..+250 ms`), audio panic/restart/rescan + real-time input meters & health; `MIDI` configures ports, profile, pads, soft pickup, Smart Macro & RGB pad previews, mappings, and event log. |
| 8 | **Graph** | `gG` / `Ctrl+g` | `Graph` / `Composition` | Interactive 5/6-column **Signal Graph** (`Sources` → `Derived` → `Lanes` → [`Macros`] → `Instruments` [`RACK`, `{z}z · {m}m` badge] → `Mixer / FX`), illuminated cubic-Bezier cables via shared `cable_graph.rs`, undo-safe wiring (`o`/`a`/`s`/`m`/`d`/`e`/`x`/`X`). `v` switches to the **Composition Graph** (`DeckView::Composition`, `view/composition.rs`): `Sources` → one `Stage` column per level of visible transforms → `Lanes` → `Instruments`, collapsing unnamed single-consumer nodes inline, solid main / dashed side / control cables, sounding nodes lit; `Enter` opens, `e` sculpts transform parameters (`h`/`l`), `d`/`x` commit `Action::Wrap`/`Unwrap`, `r` edits. Both views share cursor movement and `connected_path` lighting. |
| 9 | **Take** | `gt` / `Ctrl+t` | `Take` | Explicitly armed performance timeline (`tr` toggle, default OFF; `Auto-Record Takes` setting; Chrome `TAKE ARM` / `● REC TAKE` / `● TAKE CAPPED` badges), bar summaries, event markers, `v` Visual range selection, `Enter`/`Alt+c` keep with auto-forking, `Ctrl+s` save, `o` load, `X` confirm-guarded discard. |
| 10 | **Instrument** | `gi` / `Ctrl+i` | `Instrument` | Unified 11-module Eurorack Modular Rack (`Panel` \| `Patchbay` \| `Zones` via `H`/`L`): `Panel` (Quick `panel_pins` + module strip + 12 pre-sampled DSP `ModuleVisualView` visualizers), `Patchbay` (4-column `cable_graph.rs` with bipolar attenuverters & dashed `z-1` feedback), `Zones` (horizontal zone strip + 32-zone key/vel/choke map); universal `P` Preset Browser, `B` Sample Browser, `W` Sample Deck, `A` audition, `r` rename. |
| 11 | **Effect / Object** | `Enter` | `Effect` / `Object` | Dedicated visualizers for all 8 `EffectKind`s (EQ response, Filter + `FilterEnv` step bars, Comp/Limiter transfer + GR, Drive 3-mode curve, Chorus LFO, Delay taps, Reverb RT60) + `ObjectDeckView` for `Placement`, `Lane`, and `Channel`. |
| 12 | **Output** | `go` / `Ctrl+o` | `Output` | Non-focusable stereo oscilloscope, L/R 32-bit float meters, `0 dB` hairline, Master `HOT`/`!CLIP` latch, and Master `LIM`/`CMP` GR badge. |

### 4D. Deck-by-Deck Binding Contract

- **Arrange (`ga` / `Ctrl+a` — Placements, Overview, Roll):**
  - *Nav (`NORMAL`):* `h`/`l` bar `±1` (Placements, stepping by active `BarMap` bar length) or step `±1` (Overview/Roll) · `j`/`k` lane `±1` · `H`/`L` prev/next section · `w`/`b` section (Placements) or note event (Overview/Roll) · `0`/`$`/`G` start/end · `PgUp`/`PgDn` lanes `±6` or visible bar page · `=`/`-` quick zoom.
  - *Edit Mode (`e` … `Esc` on Placements):* `h`/`l` move start `±4` steps (`H`/`L` `±16`) · `j`/`k` move placement across lanes (or reorder lane when empty) · `,`/`.` shrink/extend length `±4` steps (`<`/`>` `±16`) · `d` duplicate · `x` delete · `r` edit · `o` toggle section/instance scope (`OwnSectionBlock`/`RevertSectionBlock`) · `s` silence lane (`SilenceLane`) · `c` capture into section · `D` detach section · `w` wrap placement chain.
  - *Verbs (`NORMAL`):* `Enter` open `Detail::Placement` (or Place workflow on empty bar; `ArrangementInspect` on Overview/Roll) · `v` views (`vp`/`vo`/`vr`) · `f` fold/unfold shared-instrument lanes · `x` release override else delete placement · `X` delete section (or lane) · `r` edit section (or rename lane) · `d` duplicate placement · `m`/`s` lane mute/solo · `[`/`]` loop start/end · `y`/`p`/`P` yank/paste.
- **Pattern (`gp` / `Ctrl+p` — Notes, Rhythm, Values, Variation, Apply/Derived, Generators):**
  - *Shared (`NORMAL`):* `h`/`l` step `±1` · `{`/`}` & `PgUp`/`PgDn` bar `±steps_per_bar` (honoring active meter) · `H`/`L` cycle `SOURCES:` chips (Derived) · `0`/`$`/`G` first/last step · `=`/`-` quick zoom · `A` audition · `d` derive/wrap · `r` edit metadata/length/rename · `f` fork · `F` freeze to literal · `I` inspect · `X` clear step / delete node (confirm) · `y`/`p`/`P` yank/paste · `;` repeat last edit · `e` enter `EDIT`.
  - *Notes:* `NORMAL`: `j`/`k` chord/sub-step voice ↓/↑ · `w`/`b` next/prev active note · `x`/`X` delete voice / clear step · `i` Step Insert · `e` enter `EDIT`. `EDIT`: `j`/`k` pitch `±1` deg (`J`/`K` `±1` oct) · `h`/`l` gate `±0.25` steps (`H`/`L` `±1.0`) · `,`/`.` velocity `±5%` (`<`/`>` `±15%`) · `[`/`]`/`#` flat/sharp accidental · `c`/`C` cycle `StepCondition` · `p`/`P` event probability `±10%` · `t`/`T` event retrigger `1..=8` · `o` stack chord voice · **`O` add independent sub-step hit (at midpoint of largest open offset gap, up to 8/step)** · **`s` subdivide step (`1→2→3→4→1`)** · **`(`/`)` musical grid snap (`0, 1/4, 1/3, 1/2, 2/3, 3/4`)** · **`n`/`N` `±0.05` micro-nudge (`0.00..=0.95`)** · **`v`/`V` cycle focused voice/sub-step hit** · `m` toggle step rest/active · `x`/`X` delete voice / clear step · `Backspace` re-inherit step (in Placement scope or `Variation`) · `w`/`b` jump note · `{`/`}` jump bar · `i` Step Insert · `Esc` normal. Action Palette `"Set Note Sub-Step Offset"` opens exact decimal/fraction entry (`0..=0.99`, e.g. `1/3`, `2/3`, `3/4`).
  - *Values:* `NORMAL`: `w`/`b` next/prev breakpoint · `Enter` exact `ValueInput` · `x` delete breakpoint · `&`/`gl` inspect/jump downstream Modulation/Control consumers · `e` enter `EDIT`. `EDIT`: `j`/`k` or `,`/`.` value fine (`±0.01` / `±1` deg), `J`/`K` or `<`/`>` coarse (`±0.10` / `±7` deg) · `h`/`l` slide breakpoint `±1` step (`H`/`L` `±4`) · `m` toggle `Hold ↔ Ramp` · `x` delete · `Enter` exact `ValueInput` · `Esc` normal.
  - *Rhythm:* `NORMAL`: `w`/`b` next/prev hit · `Enter` / `x` toggle hit · `e` enter `EDIT` (`h`/`l` step, `j`/`k`/`m`/`x`/`Enter` toggle).
  - *Derived / Generators:* `NORMAL`: `H`/`L` source chip (Derived) · `Enter` / `gs` open selected source · `e` enter `EDIT` (`h`/`l` fine, `H`/`L` coarse via `nudge_node_parameter`, coalesced undo; `r` edit) · `F` freeze to literal node. Headers and source chips show `NodeBody::summary` (`Chance 30%`, `Time scale ×3/2`).
- **Sample / Waveform (`gw` / Rack `W`):**
  - *Nav (`NORMAL`):* `h`/`l` fine scrub (`1%` visible) · `H`/`L` coarse scrub (`10%` visible) · `w`/`b` jump next/prev marker (`sample_start`, slices, `sample_end`) · `0`/`$`/`G` file start/end · `PgUp`/`PgDn` half-window page · `j`/`k` bottom toolbar control (`Cursor`, `Sensitivity`, `MinGap`, `GridDivisions`, `LoopXfade`, `SnapZero`) · `=`/`-`/`z0` (`Ctrl+=`/`-`/`0`) horizontal zoom `1.0×..128×` · `r` rename slice · `E` Offline WAV Edit picker (`Trim`, `Normalize`, `Reverse`, `Fade In`, `Fade Out`) · `T` Trim · `N` Normalize · `ta`/`tA`/`ti` Live Hardware Input Recording · `A` audition · `B` Sample Browser · `K` Slice→Rack Kit · `W` lossless RIFF WAV write-back · `e` enter `EDIT`.
  - *Edit Mode (`e` … `Esc`):* `h`/`l` fine (`H`/`L` coarse) slide active slice marker (coalesced undo) or adjust focused toolbar control · `j`/`k` switch toolbar control · `Backspace` reset · `Enter` exact `ValueInput` · `[`/`]` crop start/end · `{`/`}` loop start/end · `m` cycle `SampleLoopMode` · `v` zero-crossing snap · `s` split slice · `x`/`X` delete slice / clear all · `d`/`D` auto-slice / grid-slice.
- **Modular Rack (`gi` / `Ctrl+i` — `Panel`, `Patchbay`, `Zones`):**
  - *Shared (`NORMAL`):* `H`/`L` switch tab (`Panel | Patchbay | Zones`) · `A` audition · `P` Preset Browser *(incl. Save Preset & `R` reload)* · `B` Sample Browser (auto-inserts `Sampler -> Out.In` via `ensure_zone_sampler_module` when absent and applies RIFF `smpl`/`inst` metadata) · `W` Sample Deck · `o` route output channel · `r` rename instrument (or focused module/pin/zone) · `&`/`gl` Links · `X` delete instrument (confirm) · `e` enter `EDIT`.
  - *`Panel`:* `h`/`l` (`[`/`]`) Module pill (`Quick` + every module) · `j`/`k` vertical control (`w`/`b` group) · `e` `EDIT` (`h`/`l` fine, `H`/`L` coarse, `j`/`k` row, `J`/`K` reorder pin on `Quick`, `Backspace` reset, `Enter` exact) · `a` add module · `x` remove module (never `Out`) · `p` pin/unpin · `&`/`gl` Links. Displays all 12 pre-sampled GPU `ModuleVisualView` visualizers (`PinnedOverview`, `Vco`, `Sampler`, `Noise`, `Env`, `Lfo`, `Filter`, `Vca`, `Drive`, `LoFi`, `Resonator`, `Out`).
  - *`Patchbay`:* 4-column `cable_graph.rs` (`SOURCES` → `MODULATORS` → `PROCESSORS` → `VCA / OUT`) · `h`/`l` column · `j`/`k` module card · `w`/`b` (`[`/`]`) cycle attached cables · `e` `EDIT` (auto-selects cable; `h`/`l` fine, `H`/`L` coarse, `j`/`k` cable, `Backspace` reset, `c`/`x`/`p` patch/cut/pin) · `Enter` jump to module `Panel` or cable exact `ValueInput` · `a` add module · `c` connect cable · `C` select/edit cable amount · `x` disconnect cable (else remove module) · `p` pin cable · `&`/`gl` Links.
  - *`Zones`:* `h`/`l` horizontal Zone pill · `j`/`k` vertical Zone/Voice/Rack control (`w`/`b` group) · `e` `EDIT` (`h`/`l` fine, `H`/`L` coarse, `j`/`k` row, `J`/`K` reorder active Zone, `Backspace` reset, `Enter` exact) · `a` `"Add Zone…"` picker · `d` duplicate zone · `x` delete zone · `r` rename zone · `&`/`gl` Links.
- **Mixer (`gm` / `Ctrl+m`) & Object Details (`Channel`, `Effect`, `Lane`, `Placement`):**
  - *Mixer:* `h`/`l` channel strip (`H`/`L` & `PgUp`/`PgDn` page; `0`/`$`/`G` first/Master) · `j`/`k` vertical slot (`Fader → Pan → Insert → Send → Output → Duck`) · `e` `EDIT` (`h`/`l` fine, `H`/`L` coarse aligned with `Detail::Channel`, `j`/`k` slot, `J`/`K` reorder Insert, `m`/`s`/`b` mute/solo/bypass, `Backspace` reset, `Enter` exact) · `Enter` open Insert / bus picker / `EditDuck` / exact `ValueInput` · `o` open `Detail::Channel` · `a` add picker (`c` Channel / `f` Effect / `w` Send / `d` Duck) · `r` rename · `m`/`s` mute/solo (`b` bypass Insert) · `v` move Insert · `&`/`gl` links · `x` remove child · `X` delete channel (confirm) · `C` clear clip.
  - *Object Details:* `j`/`k` vertical control (`w`/`b` group; **bare `h`/`l` strictly no-op in `NORMAL`**) · `0`/`$`/`G` first/last · `PgUp`/`PgDn` `±6` · `e` `EDIT` (`h`/`l` fine, `H`/`L` coarse, `j`/`k` row, `J`/`K` reorder Insert on `Channel`/`Effect` or chain stage on `Placement`/`Lane`, `Backspace` reset, `Enter` exact) · `Enter` drill-down link or exact `ValueInput` · `&`/`gl` edit/bind links · `r` rename/edit/replace · `x`/`X` remove/unwrap/delete · deck-specific verbs (`Channel`: `m`/`s`/`v`/`b`/`C`; `Effect`: `m`/`v`, Filter `P`/`f`; `Lane`: `A`/`r`/`d`/`b`/`X`; `Placement`: `A`/`r`/`d`/`b`/`v`/`f`/`o`/`X`).
  - *`CHAIN` rows (`Detail::Placement` & `Detail::Lane`):* List `Project::chain(node)` source first, showing each stage's `NodeBody::summary`, bypass badge, and pointer count when shared (`×N`). `d` wraps a new transform (`Action::Wrap`), `b` toggles bypass on bypassable transforms (`Action::SetNodeBypass`), `x` unwraps (`Action::Unwrap`), `e` + `h`/`l` (`H`/`L`) nudges its parameter (`nudge_node_parameter`) while `J`/`K` reorders (`Action::ReorderChain`), `r` edits, and `Enter` opens the node.
- **Macros (`gk` / `Ctrl+k`), Bank (`gb` / `Ctrl+b`), Graph (`gG` / `Ctrl+g`), Take (`gt` / `Ctrl+t`), Devices (`gd` / `Ctrl+d`):**
  - *Macros:* `h`/`l` (`1–8`, `0`/`$`/`G`) Macro slot `M1–M8` · `j`/`k` Dial header ↔ scrollable Bindings · `e` `EDIT` (Dial: `h`/`l` `±2%`, `H`/`L` `±10%`, `Backspace` `0%`/release live, `Enter` exact; Binding: `h`/`l` `min`, `H`/`L` `max`, `J`/`K` reorder, `v` invert, `Backspace` `0% → 100%`) · `a` bind picker · `r` rename · `&`/`gl` driving Mod · `x`/`X` unbind / clear slot.
  - *Bank:* `v` toggle `Launch ↔ Material`. **Launch (`BankMode::Launch`):** `j`/`k` lane · `h`/`l` launchable slot in lane · `0`/`$`/`G` first/last lane · `e` `EDIT` (`j`/`k`/`J`/`K` reorder lane) · `Enter` launch (`Shift+Enter` immediate `at now`) · `A` audition · `a` add launch slot / lane · `r` edit phase/offset · `x` release lane · `X` drop slot · `m`/`s` mute/solo. **Material (`BankMode::Material`):** `j`/`k` node (`PgUp`/`PgDn`, `0`/`$`/`G`) · `Enter`/`l` open Pattern · `h` focus left deck · `A` audition · `d` derive · `f` fork · `F` freeze · `I` inspect · `r` rename/edit · `X` delete node (confirm).
  - *Graph:* `v` toggle `Signal ↔ Composition`. **Signal Graph:** `h`/`l` non-empty column · `j`/`k` node row (`0`/`gg` top, `G`/`End` bottom) · `Enter` jump to deck · `o`/`r` route output · `e` edit cable · `x`/`X` unlink cable / unlink all · `a` add connection (`s`/`m`/`d` quick-add Send/Mod/Duck). **Composition Graph:** `h`/`l` column · `j`/`k` node · `Enter` open · `e` `EDIT` (`h`/`l` `H`/`L` nudge transform parameter, `j`/`k` row, `d`/`x` wrap/unwrap, `r` edit) · `d` wrap · `r` edit.
  - *Take:* `h`/`l` bar (`0`/`$`/`G` start/end) · `v` visual range · `Enter` / `Alt+c` keep range · `o` load take file · `x` clear marks · `X` discard take (confirm) · `Ctrl+s` save take.
  - *Devices (`Audio | MIDI`):* `H`/`L` switch `Audio ↔ MIDI` tab · `j`/`k` vertical rows (`w`/`b` group jump; bare `h`/`l` no-op in `NORMAL`) · `e` `EDIT` (`h`/`l` cycle values, `j`/`k` row, `Backspace` reset) · `Enter` picker / run action / MIDI Learn · `r` rescan audio or MIDI ports · `Ctrl+s` save config. On `MIDI`: `a` add mapping · `p`/`P` cycle profile · `v` toggle invert · `x`/`X` delete mapping / clear all user mappings (confirm).
- **Settings (`g,` / `Ctrl+,`), Song Properties (`gP` / `Ctrl+Shift+i`), Modals & Browsers:**
  - *Settings & Song Properties:* `j`/`k` row · `w`/`b` group · bare `h`/`l` no-op in browse · `e` enter edit sub-mode (`h`/`l` fine, `H`/`L` coarse, `j`/`k` row, `Backspace` reset, `Esc` return to browse) · `Enter` exact `ValueInput` / title edit · `u`/`U` undo/redo (`gP`) · `a` add dir (`g,`) · `x` remove dir (`g,`) · `F` OS folder dialog (`g,`) · `Ctrl+s` save (`g,`) · `c` cycle boundary picker.
  - *Browsers, File Hub & Help:* `h`/`l`, `H`/`L`, `Tab`/`BackTab` switch horizontal tabs/categories (`FileHub` Export rows enter edit sub-mode with `e` for `h`/`l` cycling, `+`/`-` custom bars, and `j`/`k` row walking, keeping `H`/`L`/`Tab`/`1–5` on tabs; `Browse`/`Import` add `Backspace` parent with cursor restoration plus `~` home and `.` project jumps) · `j`/`k` list · `/` search · `A` audition · `Space` play/pause · `Enter` open/commit · `Esc` clear search / exit edit sub-mode → cancel/restore.

### 4E. Workspace Presets & Window Keys (`z` / `Ctrl+w`)

| Key | Action / Layout Preset |
| --- | --- |
| `z1` | **Compose:** Pinned `Arrange` + working `Pattern` |
| `z2` | **Perform:** Pinned `Arrange` + `Bank` (`BankMode::Launch`) + `Output` |
| `z3` | **Sound Design:** Pinned `Pattern` + `Output` + working `Instrument` (fallback `Bank`) |
| `z4` | **Mix:** Pinned `Arrange` + `Output` + working `Mixer` |
| `zz` / `zp` / `zx` / `zo` | Toggle full-screen zoom / pin focused deck / close deck / keep only focused deck |
| `zh`/`zj`/`zk`/`zl`, `zw` | Directional deck focus movement / cycle focus (`Tab`) |
| `z=` / `z-` / `z0` | Zoom Arrange/Pattern/Sample timeline in / out / reset (also `Ctrl+=` / `Ctrl+-` / `Ctrl+0`) |

### 4F. Modal Overlays (`OverlayView`)

1. **`Palette` (`:` / `Ctrl+Shift+p`):** Fuzzy Action Palette (subsequence search over actions, decks, layouts, 8 quick-add FX, themes, `"Set Note Sub-Step Offset"`, and dynamic Sections/Nodes/Lanes/Instruments/Channels/Macros/Modulations).
2. **`PresetBrowser` (`P` on Instrument):** Unified Rack preset browser (`engine_label: "RACK"`) with **6 category filter tabs** (`All` / `Synth` / `Sampler` / `Drums` / `Kit` / `Modular`), 4 bare neutral defaults (`Init Synth`, `Blank Sampler`, `Blank Kit`, `Blank Modular`), Save Preset action, and instant non-destructive audio preview from a full `Project` snapshot (`j`/`k` preview, `/` search, `A` audition, `Space` transport, `Enter` single-transaction commit, `Esc` zero-trace restore).
3. **`GrooveBrowser` (`P` on Filter Effect):** Filter groove browser across the 128-slot `FilterEnv` bank (`24` MIT factory grooves + user grooves) with preview on scroll, Save-to-Bank (`s`), Fork-to-Node (`f`), and Load Bank picker (`o` / `Action::LoadGrooveBank`).
4. **`SongProperties` (`gP` / `Ctrl+Shift+i`):** Modal editor (with `e` … `Esc` edit sub-mode) for Title, Tempo (BPM), **Time Signature** (14 musical presets via `h`/`l` or exact `N/D` via `Enter`; sections and instances support per-section meter overrides with `BarMap` proportional bar rulers and compound `/8` beat grouping), Key Root, Scale (all **13** `NAMED_SCALES`), Harmony, Feel, Length (Bars), End Rule, Launch Quantize, Edit Timing, and Late Tolerance — all on the `u` undo stack.
5. **`ValueInput` (`Enter` on scalar controls):** Unified exact entry modal with instant parse validation and formatted preview across Pattern Values, sub-step offsets (decimal `0..=0.99` or fraction `1/3`, `3/4`), Time Signatures (`N/D`), all `ParamAddress` controls, Rack zone structural fields, Macro dials, Placement offsets, and Song Properties.
6. **`FileHub` (`gf`, `Ctrl+Shift+f/o/s/e`):** 5-tab Quick Open (New, Recent, Bundled Examples, Live Takes), Browse (pure directory manager with subdirectory cursor memory on `Backspace`/`..`, `~` home, `.` project, and `.rbs` import preview when `feature = "rbs"` is enabled), Save & Bundle, Import (Filter Groove Banks, Preset Library, MIDI profiles & `.rbs`; auto-closes on preset/groove-bank/profile load), and Export (WAV/Stems, with `e` edit sub-mode), universal `/` search, `H`/`L`/`Tab`/`1–5` tabs, and `F` native OS dialogs.
7. **`Browser` (`B` / `gS` / `Sample` rows):** Universal `/` sample browser with async off-thread preview decoding, instant auditioning, and automatic `Sampler -> Out.In` module insertion + RIFF `smpl`/`inst` metadata application on the active Rack zone.
8. **`Authoring` (`n` / `d` / `r` / `tA` / workflow keys):** Typed modal draft forms for creating/editing nodes, transforms, variations, lanes, sections, instruments (`SoundChoice::{Template(RackTemplate), Preset(String), Sampler { path, label }, Folder { path, label }}`), channels, effects, sends, ducks, bounces, and 24-bit audio recording (`RecordDraft`).
9. **`Settings` (`g,` / `Ctrl+,`):** Persisted `UserConfig` editor (with `e` … `Esc` edit sub-mode): theme, startup preset, output monitor, follow, `Auto-Record Takes`, default BPM/key, project Live Timing, and auto-refreshing `sample_dirs` / `preset_dirs`.
10. **`Help` (`?` / `Ctrl+Shift+/`):** 7-tab wrapped, universal `/` searchable reference (`All`, `Navigate`, `Compose`, `Node Algebra`, `Sound & FX`, `Live & Jam`, `Files & CLI`; `h`/`l`/`H`/`L`/`Tab` switch tabs).
11. **`Confirm`:** Unsaved-dirty & destructive protection guarding Quit, New, Open, ImportRbs, DeleteChannel, ClearMidiMappings, and DiscardTake.
12. **`Tutorial`**, **`Picker`**, **`EventInspection`**, **`Inspect`/`Assets`**, and **`PrefixMenu`** legends (`g`, `t`, `z`, `v`, `S`).

---

## 5. 24-Bit Audio Recording & Hardware MIDI Control

### 5A. Audio Input & 24-Bit WAV Recording (`crates/app/src/{devices.rs,recording.rs}`)

- **Device & input setup (`Devices · Audio` tab via `Ctrl+d` then `H`/`L`):** Select input/output devices, sample rate, buffer size, cue out, mono/stereo channel capture (`Stereo`, `Left (Ch 1)`, `Right (Ch 2)`), input monitoring (`Off`, `Auto` [monitor while armed/recording], `On`), latency trim (`-250..+250 ms`), and recovery actions (`Audio Panic`, `Restart Audio`, `Rescan Devices`).
- **Capture workflows (`ta`, `tA`, `ti`, `Action::StartAudioRecord`):**
  - `ta` toggles quick recording immediately; `tA` opens the `Record Audio` workflow dialog (`RecordingMode::{Synced, CountIn, Free}`, target bar length, destination New Sampler or existing Rack Zone, optional Arrange placement); `ti` cycles input monitoring (`Off` / `Auto` / `On`).
  - `Action::ConfigureAudioInput` and `Action::StartAudioRecord` / `StopAudioRecord` / `CancelAudioRecord` expose the same capture and routing controls over JSONL, `--ctl`, and `cadence mcp`.
  - Audio captures off the RT thread via a lock-free SPSC ring, resamples cleanly when input/output hardware sample rates differ, applies latency trim, writes a portable 24-bit PCM WAV under `<project>/recordings/` (or the configured session recordings directory for untitled projects), and commits a `Sampler` Rack instrument + `Notes` Node + Lane + Placement in one undoable transaction.

### 5B. Hardware MIDI Learn, Overdub Recording & Bi-Directional Feedback (`crates/core/src/midi_map.rs`, `crates/app/src/midi/`)

MIDI mapping and feedback are data-driven and hardware-agnostic inside `cadence-app`, with raw wire encoding isolated to `cadence-engine::midi`:

- **Device Profiles (`UserConfig::midi_profile`):** `"generic"`, `"standard_cc"`, and `"minilab3_daw"` (Arturia MiniLab 3 DAW-mode integration).
- **Sources & Value Modes:** `MidiSource::{Cc, Note, PitchBend}` (channel-scoped or omni); `MidiValueMode::{Absolute, RelativeSigned, RelativeOffset64, Trigger, Toggle, Momentary}` with `[min, max]`, `invert`, and soft-pickup takeover (`pickup: true`) so absolute knobs catch the active value smoothly without jumps.
- **Bindable `MidiTarget`s:** `Param { address }` (any automatable `ParamAddress` across Sound & Score: `Rack`, `Zone`, `Module`, `Cable`, `Channel`, `Send`, `Effect`, `Macro`, `Node`, `Lane`, `Song`, `Section`), `FocusedMacro { slot: 0..8 }` (tracks focused Effect/Channel controls, Project Macros 1–8 outside object decks, or active Rack controls prioritizing continuous `!param.is_discrete()` `panel_pins` first, then continuous active-zone module controls, then `RackParam`s, then discrete pins), `ProjectMacro { slot: 0..8 }`, `LaneGain`, `Transport` (10 `MidiTransportAction`s + universal MMC), `LaunchSection`, `LaunchLaneSlot`, `MuteLane`, `SoloLane`.
- **1-Key MIDI Learn (`M`):** Resolves the focused target automatically (`Macro` slot → `Midi` row → object-deck automatable parameter → `Mixer` channel gain/pan/send → `Bank` launch slot → active Rack's first pinned control, first Filter cutoff, or Rack Cutoff). Pressing `x`/`Backspace` while armed unlearns; `Esc` cancels. Learned mappings persist globally in `UserConfig::midi_mappings`.
- **Note & CC Recording (`R`):** Enters notes in step-entry mode when stopped; while playing, overdubs quantized polyphonic chords and lazily creates/updates `Values(Normalized, Ramp)` automation curves for any moved MIDI CC or Project Macro (`1500 ms` gesture undo coalescing).
- **Bi-Directional Feedback (`FeedbackProtocol::{None, StandardCcNote, ArturiaDaw}`):** `App::sync_midi_feedback` emits pure semantic `MidiFeedback` events (`InitDawMode`, 2-line OLED `Display` with value bar, RGB pad LEDs across `MidiPadMode::{Notes, Sections, Mutes}`, `TransportLedKind` LEDs, and CC echo) translated to hardware bytes by `cadence-engine::midi`.
