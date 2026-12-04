# Workspace Architecture, Derived Causal Starfield, Option A Lenses & Interaction

This specification defines Cadence's headless controller (`crates/app`) and native interaction model: the unidirectional `WorkspaceView` projection, the **Stationary Derived 4-Quadrant Causal Starfield** with two-stage `focus_id` (Cursor) vs. `center_id` (Living Hero) navigation, strictly orthogonal **`Map | Lens`** modes with continuous zoom and `lens_stack` exact restore, the **Slim Floating Unrolled Arrangement Ribbon**, **4 Tucked/Auto-Ghosting Corner Moons**, **Full-Stage Option A Graphic Lenses** across every node kind, **Composable 4–8 Petal Sub-Ring Radials**, **First-Class `winit` Mouse & Trackpad UX**, zero-jitter fixed-width top chrome, Earned-Split Sheets, and the **5-Tab Keyboard-Native `FileHub`**.

> **Related specifications:** [Unified Graph Model](graph-model.md) · [Slug GPU Renderer](slug-gpu-renderer.md) · [DSP & Audio Engine](dsp-and-audio-engine.md) · [Protocols & Persistence](protocols.md) · [Design Decisions](../design-decisions.md) · [Verification](../verification.md)

---

## 1. Unidirectional Presentation & Action-First Routing Spine (`crates/app` -> `crates/gui`)

`App::workspace_view(&self, telemetry: &AudioTelemetry) -> WorkspaceView` projects an immutable, serialization-free snapshot of the current frame. All domain values, dB/Hz/pan/note labels, meter normalizations, filter modulation sweep corridors (`resolve_effective_param`), and display enums are computed in `crates/app::view` (composing `cadence_core::dsp::*`) and exported via `cadence_app::view::prelude`:

```text
WorkspaceView
├── chrome: ChromeBarView           (fixed-width slots: Map | Lens badge, Title + dirty, 001.1.1 playhead,
│                                    BPM/meter/Key+Scale, active section/pass, 48k · 256 / !XRUN, CPU,
│                                    -118.2 dB, StereoMeter, Mini Scope, !CLIP/HOT, status toast, footer_hints)
├── mode: WorkspaceMode             (Map | Lens(LensFrame), backed by lens_stack: Vec<SavedLensContext>)
├── starfield: StarfieldView        (derived causal 2D world layout, Living Hero center_id faceplate,
│                                    focus_id cursor, cam_zoom, pan_x/pan_y, Bezier wires, Flash tags, ghosts)
├── ribbon: Option<ArrangementRibbonView>
│                                   (slim floating ~780 × 28 px unrolled timeline w/ 2 px rig density slivers)
├── moons: CornerMoonsView          (TL Roadmap, TR Harmony & Groove, BL Pinned & Auto-Follow, BR Macros;
│                                    auto-ghosting in Map, tucked ~0.75× scale in Lens)
├── lens: Option<LensView>          (full-stage ~80% W × 73% H Option A graphic lens when mode == Lens)
├── jam_hud: Option<JamHudView>     (chromatic & scale-degree performance strip targeting Poly / Split / DSP)
├── radial: Option<RadialHaloView>  (composable 4–8 petal sub-ring halo, dynamic skrifa widths, moon tethers)
├── sheet: Option<SheetView>        (Earned-Split SinglePane | SplitPane floating glass modal)
└── confirm: Option<ConfirmView>    (dirty-state safety guard with Save & Continue [s] / Discard / Cancel)
```

### 1.1 Two Clean Command Currencies & Single Binding Catalog
- **`Action`** (`crates/app/src/action.rs`, dispatched through `App::apply`): All musical domain, session, transport, clip-clear (`Action::ClearClips`), and host mutations.
- **`UiCommand`:** Pure-UI focus, mode/zoom/pan, `lens_stack`, ribbon, corner-moon, radial, sheet, and confirmation transitions.
- **Single Declarative Binding & Action Catalog:** One authoritative catalog in `crates/app` derives:
  1. The modal keyboard router (`crates/app/src/router/`),
  2. Context-sensitive `WorkspaceView.footer_hints` (`cadence-gui` contains zero hardcoded keybind or mode-hint prose),
  3. The categorized, zero-ellipsis wrapped `?` Help Sheet, and
  4. The 4-column Title-priority fuzzy **Non-Ex Action Palette (`:` / `Ctrl+Shift+p`)** with verified shortcut badges (zero Ex-command syntax).
- **60 Hz View Caching & Input Coalescing:** `App` caches `(revision, live_hash) -> ScoreTimeline`, `(revision, fold_mask) -> StarfieldLayout`, and `(node_id, sample_ptr, view_start, view_end, bins) -> WaveformPeaks` so steady-state 60 Hz redraws perform zero redundant graph walks or PCM rescans. Held `KeyEventKind::Repeat` events coalesce per frame with smooth acceleration (`1× -> 2× -> 4×`), while undo coalescing breaks cleanly on `KeyEventKind::Press`.

---

## 2. Stationary Derived 4-Quadrant Causal Starfield (`crates/app/src/starfield/`)

### 2.1 Purely Derived World-Space Topology (`world_x, world_y`)
Every node's world coordinates `(world_x, world_y)` are computed deterministically from its topological causal rank and stable lane order — **zero persisted pixel coordinates and zero shadow layout state**. Any project (`--empty`, `.rbs` import, live `--ctl` or `cadence mcp` graph edit) lays out cleanly and overlap-free automatically:

- **North Horizon (Score Roadmap):** `Section` nodes lay out Left → Right along the top horizon, arching `VoltaPass` branches North and annotating `Segno`, `Coda`, `Fine`, `D.S.`, `D.C.`, `To Coda`, and `LoopBack` transitions cleanly with vector `IconId` markers.
- **West → East Causal Signal Ranks (7 Ranks):**
  - **Rank 0 (`Material`):** Vertical stack of root generators (`Notes`, `Euclidean`, `Curve`).
  - **Rank 1 (`Algebra & Demux`):** `Transform` chains and `Split` key/velocity/choke demuxers.
  - **Rank 2 (`Sources & Voices`):** Audio sources (`Vco`, `Sampler`, `Noise`, `AudioIn`) and `Poly` voice origins.
  - **Rank 3 (`Primary Shaping`):** Primary `Filter` stages, flanked by **North Modulators** (`Lfo`, `Macro`) and **South Envelopes** (`Env`).
  - **Rank 4 (`Post-Voice Tone & Dynamics`):** `Drive`, `LoFi`, `Resonator`, `Vca`, `Eq`, `Compressor`, `Limiter`, `Chorus`, `Delay`, `Reverb`.
  - **Rank 5 (`Console Buses & Returns`):** `BusRole::Group` buses and **South `BusRole::Return` FX** buses.
  - **Rank 6 (`Master Sink`):** The non-deletable `BusRole::Master` output sink.

### 2.2 Rank-Aware Wire Routing, Broadcast Hygiene & Local Hero Breathing
1. **Rank-Aware West Margin Routing:** Same-column `Rank 0` `Material` links route smoothly along the West margin by topological rank (`rank == 0`), avoiding cross-card tangles.
2. **Large-Graph Broadcast Hygiene:** In dense graphs (`> 50` nodes), non-1-hop broadcast wires spanning `>= 3` causal ranks collapse automatically into subtle endpoint badges until hovered or focused, keeping the Starfield scannable while revealing full paths immediately on focus.
3. **Local Hero Breathing at Projection:** To give the centered Living Hero generous interactive room without mutating world topology, the projector applies local breathing offsets around `center_id` — `±X` (`~28..74 px`, opening `>= 80 px` clickable Bezier wire corridors flanking the Hero) and `±Y` (`~26 px`) — while keeping `(world_x, world_y)` strictly invariant.
4. **Ephemeral Group Fold/Peek Browsing:** Folding or peeking inside a `Visual` or `Poly` `Group` updates ephemeral view state only — it never dirties the document or pushes an Undo entry.

### 2.3 Two-Stage Navigation: Cursor (`focus_id`) vs. Living Hero (`center_id`)
Navigation strictly decouples **browsing (`focus_id`)** from **committing focus (`center_id`)**:
- **`h / j / k / l` (and Arrow keys):** Moves **`focus_id` only** across the Starfield with **`0.0 px` camera motion** for all on-screen nodes, eliminating disorienting map jumps while inspecting neighbors.
- **`[` / `]`:** Cycles `focus_id` strictly around `center_id`'s wired 1-hop neighborhood ring.
- **`Esc`:** Snaps `focus_id` instantaneously back to `center_id` (when no modal/radial/lens consumes it).
- **`Enter` (`focus_id != center_id`):** Promotes `focus_id -> center_id`, smoothly bringing it to Hero status while **preserving exact `cam_zoom`**. (`Shift+Enter` promotes and dives straight into its Option A `Lens`.)
- **`Enter` (`focus_id == center_id`):** Dives into `WorkspaceMode::Lens` for the active Living Hero (pushing `SavedLensContext` onto `lens_stack`).
- **`H / J / K / L`:** Direct 1-step Jump-and-Promote (moves `focus_id` and immediately promotes `center_id`).
- **`f` Flash Teleport:** Stamps inline lowercase `SafeTag` pills on visible cards (`1`-char case-insensitive `SafeTag`s for the primary `~20` targets, extending cleanly into `2`-char lowercase sequences `sa`, `sb`, ... when more than `20` nodes are visible).

---

## 3. Strictly Orthogonal `Map | Lens` Modes, Continuous Zoom & `lens_stack`

`WorkspaceMode::Map` and `WorkspaceMode::Lens(LensFrame)` are **strictly orthogonal**: zooming never implicitly flips modes, and `Lens` editing never mutates Starfield camera state.

### 3.1 Continuous `Map` Zoom & Pan (`cam_zoom ∈ [0.35, 1.75]`)
- **`0`:** Fit entire graph cleanly inside the viewport (`~0.52×` typical display zoom).
- **`1`:** Snap to `1.00×` working zoom.
- **`-` / `=`:** Geometric zoom step (`÷1.18` / `×1.18`).
- **Scroll Wheel / Trackpad Pinch:** Cursor-anchored continuous zoom preserving the world point under the pointer.
- **Empty-Sky Drag:** Free `(pan_x, pan_y)` translation; **`c`** or **`Home`** smoothly re-centers on `center_id`.
- **Always-Live Hero Faceplate:** `center_id` renders its active Living Hero faceplate (title, live meter/activity, primary readout) across every zoom level.

### 3.2 `lens_stack` Exact Dive & Restore
- Entering a `Lens` pushes `SavedLensContext { cam_zoom, pan_x, pan_y, center_id, focus_id }` onto `lens_stack` and switches to `WorkspaceMode::Lens(LensFrame)`.
- **`Backspace` / Mouse Back:** Pops `lens_stack` one frame at a time and restores exact `saved_zoom`, `saved_pan`, `center_id`, and `focus_id`. **Mouse Forward** re-enters popped history when unchanged.
- **`g0` / `g1`:** Pop cleanly back to `WorkspaceMode::Map` before applying Fit (`0`) or `1.00×` (`1`) zoom.

---

## 4. Slim Floating Unrolled Arrangement Ribbon (`g r`)

Toggled via `g -> r`, the **Slim Floating Arrangement Ribbon** (`~780 × 28 px`) floats centered directly below the slim top chrome bar — clear of the TL/TR Corner Moons and clear above the `Lens` stage (`y >= 96 px`):

- **Proportional Unrolled Timeline:** Projects every unrolled `SectionSpan` emitted by `walk_score(&Project)` with exact proportional widths across mixed time signatures, pass superscripts (`¹`, `²`, `³`), BPM/meter/Capo delta badges, and nonlinear roadmap icons (`IconId::{Segno, Coda, Vamp, Loop}`).
- **`2 px` Rig Density Slivers:** Renders stacked `2 px` domain-colored horizontal arrangement-density slivers inside each span showing which active rigs/parts play on that pass.
- **Exact-Pass Vamp & Playhead:** Locks Vamp visual brackets to the exact active pass span and sweeps an emerald playhead strictly inside the playing span's visual bounds.
- **Direct Interactive Controls:**
  - **Hover:** Cross-illuminates that section's active rigs across the Starfield.
  - **Click:** Seeks transport to that exact unrolled pass/bar.
  - **`Alt+Click` / Right-Click:** Toggles exact-pass Vamp lock on that span.
  - **Double-Click:** Dives directly into the `Conductor Orbit` Option A Lens for that `Section`.

---

## 5. Four Tucked / Auto-Ghosting Symmetrical Corner Moons (`Alt+1..4` / `Tab`)

Four compact radial moon arcs anchor the viewport's four corners for peripheral orientation and instant live performance without consuming horizontal or bottom dock real estate:

| Chord | Corner | Domain | Live Contents & Interactive Behavior |
| --- | --- | --- | --- |
| **`Alt+1`** | **TL** | **Roadmap** | Active `Section` bar/beat progress arc, next nonlinear branch (`Volta` / `D.S.` / `D.C.` / `To Coda` / `Fine`), Vamp state, and live `Capo` offset. |
| **`Alt+2`** | **TR** | **Harmony & Groove** | Live **Tonnetz Triad** readout (direct **`P` / `L` / `R`** Neo-Riemannian triad flips when focused), Mini-Orbit beat ring, and Pocket Swing indicator. |
| **`Alt+3`** | **BL** | **Pinned & Auto-Follow (`z`)** | User-pinned parameters (`z`) plus contextually auto-followed DSP/Bus parameters. **Downstream Voice Auto-Follow:** Whenever a `Notes` or `Sampler` node is active inside `Phrase Bloom` or `Waveform` Lens, BL Auto-Follow deterministically surfaces that chain's **downstream voice `Filter`, amp `Env`, and `Group` `Bus`** for 1-click/scroll timbral sculpting without leaving the lens. |
| **`Alt+4`** | **BR** | **Performance Macros (`gm`)** | Rotary `Macro` moons showing live modulation arcs and MIDI Learn state; pressing `Enter` dives into the `Macro` Topology Lens. |

- **`Tab` / `Alt+1..4`:** Focuses or cycles across the four Corner Moons (`h/l` selects moon item, `k/j` or scroll wheel sculpts, `Esc` returns focus).
- **Auto-Ghosting in `Map`:** Whenever `focus_id`'s projected Starfield card overlaps a Corner Moon arc, that moon smoothly ghosts (`alpha -> 0.14`) so map cards stay unobstructed.
- **Tucked Scale in `Lens`:** In `WorkspaceMode::Lens`, all four Corner Moons render at tucked scale (`~0.75×` radius) with **`0.0 px` overlap** against the centered Option A Lens stage.
- **Sky-Clamped Corner-Moon Radials:** Opening a radial from a Corner Moon clamps the halo cleanly inside the open sky and connects it to the moon with a subtle Bezier tether.

---

## 6. Full-Stage Option A Graphic Lenses (`~80% W × 73% H`, Strict Input Firewall)

Pressing `Enter` on the Living Hero (or double-clicking any card) opens a centered full-stage **Option A Graphic Lens** (`~80% W × 73% H`) over the dimmed Starfield with **strict input isolation**: while `mode == WorkspaceMode::Lens`, Starfield pan and wheel-zoom are 100% blocked so every drag, wheel tick, and local key belongs exclusively to the active Lens (while Corner Moons remain accessible in the tucked margins).

Every `NodeBody` variant in Cadence maps directly to a dedicated interactive Option A Graphic Lens:

| `NodeBody` Kind(s) | Option A Graphic Lens | Interactive Visual Surface & Direct Controls |
| --- | --- | --- |
| **`Section`** | **Conductor Orbit** | Circular orchestration wheel displaying active/inherited/suppressed parts (`resolve_section_orchestration`), `+ Add`, `- Suppress`, `Swap`, `MuteOverride`, `PhaseOffset`, `Transpose`, `Pin`, `Capo`, and nonlinear `Segno`/`Coda`/`Fine`/`D.S.`/`D.C.` roadmap transitions. |
| **`Notes`** | **960 PPQ Phrase Bloom** | Exact rational `960 PPQ` pitch × tick canvas with meter-derived bar lengths, `/2`/`/3`/`/4`/`/5` tuplet brackets, ties (`=`), polyphonic chords (`1..=8` tones) with live chord-name analysis, `VEL` velocity lane, ghost references, per-note `e` radial, and BL Auto-Follow downstream voice controls. |
| **`Sampler`** | **Waveform & Slice** | Stereo `PEAK_BINS` waveform with horizontal zoom/pan, overview minimap, beat/time ruler, live voice playheads, transient & grid slice markers (`dsp::slice::*`), **`Z` (`Shift+Z`) Zero-Snap** toggle (+ clickable pill + `e` radial), undoable destructive buffer ops (`Trim`, `Normalize`, `Reverse`, `FadeIn`/`FadeOut`), and BL Auto-Follow downstream controls. |
| **`Filter`, `Eq`** | **2D Bode & Spectrum** | Analytical `cadence_core::dsp` frequency-magnitude curve (`filter_mix_magnitude_db`, `eq_response_db`), real modulation sweep corridor computed from incoming `Control` wires via `resolve_effective_param`, and 2D draggable Cutoff/Resonance/HPF/Shelf/Peak handles. |
| **`Env`, `Curve`** | **Breakpoint & ADSR** | Interactive stage/breakpoint canvas with draggable time/level handles, `SegmentShape` (`Hold`/`Linear`/`Smooth`/`Exp`) sculpting, `CurveClock`/`CurveDomain` badges, and live envelope cursor. |
| **`Vco`, `Noise`, `AudioIn`** | **Oscilloscope & Unison / Input Stage** | Isolated dry rising zero-crossing trigger-locked `Oscilloscope` (`< 1e-4` silence floor) paired with interactive 2D Unison Detune/Spread pad (`Vco`), White/Pink + HPF/LPF contour (`Noise`), or live hardware input meter & latency trim (`AudioIn`). |
| **`Lfo`** | **LFO Waveform & Phase** | Live tempo-synced or free-Hz waveform cycle plot with phase cursor, bipolar/unipolar range guides, and connected modulation target list. |
| **`Drive`, `Compressor`, `Limiter`, `LoFi`, `Vca`** | **1:1 Transfer Curve & Dynamics / VCA** | Exact `cadence_core::dsp` 1:1 input-vs-output transfer curve (`drive_transfer_sample`, `soft_knee_gr_db_f64`, `lofi_transfer_sample`), live `GrMeter` gain-reduction bar, threshold/knee/ceiling/bit-rate/VCA bias handles. |
| **`Reverb`, `Delay`, `Chorus`, `Resonator`** | **Space / Tap / Mod / Modal Field** | Analytical RT60 & HF-damping decay field (`Reverb`), tempo/stereo/ping-pong tap constellation (`Delay`), quadrature BBD modulation field (`Chorus`), and 32-mode damped frequency/decay spectrum (`Resonator`). |
| **`Split`, `Euclidean`** | **Polyrhythm & Zone Matrix** | Interactive `EventRoute` pad/key/velocity/choke zone grid with hit LEDs and single-key pad audition (`Split`), or circular Bjorklund step polygon with rotation & pulse handles (`Euclidean`). |
| **`Transform`** | **Live Input → Output Diff** | Side-by-side incoming vs. transformed rational event stream visualization showing pitch, timing, velocity, and probability diffs live as operator parameters change. |
| **`Bus` (`Group`/`Return`/`Master`), `Macro`** | **Soundstage Console & Macro Topology** | Stereo pan/width soundstage field, insert strip, honest continuous `StereoMeter` (`hot` / latched `!CLIP` + `ClearClips`), and send/return routes (`Bus`); or multi-target fan-out attenuverter/curve topology (`Macro`). |

---

## 7. Composable 4–8 Petal Sub-Ring Radials & Strict Key Dispatch Precedence

### 7.1 Composable Sub-Ring Radial Laws
- **4–8 Petal Maximum per Ring:** Every radial menu caps visible petals at `4–8` items by composing clean sub-rings (`Transform >`, `Sections >`, `[r] Score Jump >` strictly on `Score` wires, starter rigs on `--empty` graphs, full module creation including `Env` and `Noise`).
- **Dynamic `skrifa`-Measured Widths:** Petal pill widths derive directly from `skrifa` monospace glyph advances — zero truncated or ellipsized petal labels.
- **`{h, j, k, l}`-Free `SafeTag` Invariant:** All petals use `SafeTag` (`a..g, i, m..z`) plus explicit punctuation slots (e.g., `,` for Settings). `h/l` rotates around the ring; `k/j` (`K/J` coarse `5×`) sculpts; `=` enters exact value input (`"440Hz"`, `"-3dB"`); `Backspace` resets to `default_norm` (or `inherit` on `Section` overrides); `W` (`Shift+W`) opens the Parameter Bind sub-ring (`[m]` Bind to `Macro`, `[c]` Attach `Curve`/`Lfo`, `[p]` Plug held Cord, `[i]` MIDI Learn).
- **Decoupled `e` Sculpt vs. `x` Node Ops:**
  - **`e` (Sculpt Radial):** Contains strictly non-destructive parameter and content sculpting (never node deletion).
  - **`x` (Node Ops Radial):** Contains destructive/structural node operations — **`xx`** Dissolve (removes node and heals upstream → downstream wires), **`xd`** Delete (removes node and incident wires cleanly), **`xr`** Rename, plus **`xw`** Unplug active wire.
- **`z` Global Pin & Group Leader:** `z` stays reserved globally as the **Pin & Group Leader** (pinning parameters to the BL Corner Moon, folding/unfolding/wrapping/unwrapping `Group`s), while Sampler Zero-Snap binds cleanly to **`Z` (`Shift+Z`)**, its clickable lens pill, and the Sampler `e` radial.

### 7.2 Strict Key Dispatch Precedence
Every keyboard event dispatches top-to-bottom through one strict priority gate — the first active layer that handles or owns the key consumes it:

1. **`Confirm` / Active `TextInput`** (dirty confirm `[s]`/`[d]`/`Esc`, exact-value input, rename box, filter query box)
2. **Active `Radial`** (`SafeTag` petals, `h/l` rotate, `k/j` sculpt, `Esc` pop sub-ring / close)
3. **Active `Sheet`** (`Modal Filter Law`, `Tab`/`Shift+Tab` sheet tabs, `Esc` exit filter / close)
4. **Active `Lens` Local Keys** (e.g., `Phrase Bloom` tuplet/tie/chord editing, `Sampler` `Shift+Z` Zero-Snap, `Conductor Orbit` deltas; never leaks pan/zoom to Map)
5. **Corner Moon Focus (`Alt+1..4` / `Tab`)** (e.g., TR Tonnetz `P`/`L`/`R` flips, BL/BR value sculpting)
6. **Global Chord Leaders (`g`, `z`, `f`, `;`, `Space`, `:`, `?`)** (`Space` stops active audition or toggles Play/Pause; `g0`/`g1` pop back to `Map` before zooming; `g r` toggles Ribbon; `gP` opens Song Properties; `gm`/`gs`/`gd`/`go`/`g,`/`gt` open targets; `C` clears latched clips)
7. **`Map` Mode Keys** (`hjkl` stationary cursor, `[`/`]` 1-hop ring, `Enter`/`Shift+Enter` promote/dive, `HJKL` jump-promote, `0`/`1`/`-`/`=` zoom, `c`/`Home` center, `a`/`i`/`w`/`e`/`x`/`y`/`p`/`Y`/`P`/`m`/`s`/`u`/`U`)

---

## 8. First-Class `winit` Mouse & Trackpad Engine

`src/host/gui.rs` translates `winit` mouse and trackpad gestures into typed **`PointerEvent`**s (`Move`, `Down`, `Up`, `Wheel`, `Pinch`) hit-tested against the renderer's co-emitted **`HitMap`** (`crates/gui/src/hit.rs`) in strict z-order:
`Confirm > Radial > Sheet > Corner Moons & Ribbon > Active Lens > Starfield Cards & Ports > Bezier Wires > Empty Sky`.

| Gesture | Context | Action |
| --- | --- | --- |
| **Left-Click** | Starfield Card | Promotes clicked card to `center_id` (preserving `cam_zoom`). |
| **`Shift+Click`** | Starfield Card | Moves `focus_id` cursor only (`0.0 px` camera motion). |
| **Double-Click** | Starfield Card / Ribbon Span | Dives directly into the node's Option A Graphic `Lens` (pushing `lens_stack`). |
| **Left-Drag** | Empty Sky (`Map` only) | Free continuous `(pan_x, pan_y)` translation (blocked in `Lens` mode). |
| **Scroll Wheel / Pinch** | Empty Sky (`Map`) / Control / Lens | Cursor-anchored continuous zoom in `Map`; fine parameter scrub on hovered Corner Moon / Radial / Slider; horizontal/vertical scroll or zoom inside active `Lens`. |
| **Right-Click** | Card / Wire / Corner Moon / Sky | Opens the contextual Composable Radial at the pointer. |
| **Right-Hold + Flick (`> 38 px`)** | Anywhere | **Marking-Menu Flick:** Dragging past `38 px` toward a petal direction highlights and commits that radial action on button release in one fluid gesture. |
| **Pointer-Locked Drag Scrub** | Any Knob / Fader / Petal / Moon / 2D Handle | Engages `CursorGrabMode::Locked` (falling back to `Confined`) for infinite continuous drag scrubbing with **`Shift` = `0.2×` fine precision** and single-entry undo coalescing on release. |
| **Mouse Back / Forward** | Global | Pops (`Backspace`) or re-enters `lens_stack` navigation history. |
| **Wire Hover & Click (`<= 9 px`)** | Bezier `SmartWire` (`HitShape::QuadBezier`) | Highlights signal path and opens Wire Sculptor (`w`) or toggles mute/unplug cleanly. |
| **Magnetic Drag-to-Patch** | Card Port Dot or `Shift+Drag` Card → Card | Draws a live patch cable with a **`+18 px` magnetic snap halo** onto domain-valid target ports, connecting a `SmartWire` atomically (undoable via `u`). |

---

## 9. Zero-Jitter Top Chrome, Jam HUD, Earned-Split Sheets & 5-Tab `FileHub`

### 9.1 Zero-Jitter Fixed-Width Top Chrome & Jam HUD (`;`)
- **Fixed-Width Zero-Jitter Slots:** Every live readout in the slim top chrome bar occupies a deterministic `skrifa`-measured slot so rapidly changing numbers never shift neighboring items:
  - `Map | Lens` mode pill
  - `Title` + dirty indicator (`*`) — no `[rN]` revision badge in chrome
  - `001.1.1` bar.beat.sub playhead + BPM + meter + active Key/Scale
  - Audio status pill (`48k · 256`, switching to high-contrast `!XRUN` on buffer underrun)
  - Fixed-width `CPU 100%` readout, fixed-width `-118.2 dB` level readout, `StereoMeter`, Mini Scope, and reserved `!CLIP` / `HOT` slot (clicking `!CLIP`, pressing `C`, or double-Stop dispatches `Action::ClearClips`)
  - Transient status toasts auto-expire cleanly without shifting chrome geometry
- **Jam Performance HUD (`;` / `Ctrl+Shift+j`):** Compact translucent bottom performance strip supporting `GroupScope::Poly` synths, **`NodeBody::Split` drum kits**, and DSP chains (`Tab`/`Shift+Tab` cycles targets), featuring a 13-key chromatic keybed (`z s x d c v g b h n j m ,`), scale-degree number keys (`1..8`) with **inline `[key]` Chord/Scale degree hints**, `<`/`>` octave shift, `-`/`=` velocity, `Shift`/`'` accent, and live `Record` capture into rational `960 PPQ` `Notes` nodes.

### 9.2 Earned-Split Floating Stage Glass Sheets & Modal Filter Law
Floating Stage Glass sheets choose strictly between **`SheetLayout::SinglePane`** (focused full-width lists and forms) and **`SheetLayout::SplitPane`** (earned strictly where a rich live preview or diagnostic inspector adds value). All form sheets compute dynamic `label_w` (`156–240 px`) via `skrifa` and unify tab switching on **`Tab` / `Shift+Tab`** (plus `1..9`):

| Sheet | Shortcut | Layout | Key Features & Modal Filter Law |
| --- | --- | --- | --- |
| **App Settings** | `g,` | `SinglePane` | `[1] Theme & UI` (inline Theme color swatches, `UI Scale` `85%..150%`, Font selector `JetBrains Mono` / `Intel One Mono`), `[2] Audio`, `[3] MIDI`, `[4] Defaults` (`D4 (62)` root display, multi-row Sample/Preset directory lists). |
| **Song Properties** | `gP` | `SinglePane` | Project title, default BPM, `TimeSignature`, root Key/Scale, global swing, `EndRule`, and entry `start_section`. |
| **Action Palette** | `:` / `Ctrl+Shift+p` | `SinglePane` | **Query-Focused** 4-column launcher with Title-priority fuzzy ranking across all typed actions and verified shortcut badges (`↑/↓`, `Ctrl+n/p`, `Ctrl+j/k` move selection). |
| **Help & Keymap** | `?` | `SinglePane` | **List-Focused** categorized binding reference derived from the single routing catalog with zero-ellipsis line wrapping. |
| **Sample & Preset Browser** | `gs` | `SplitPane` | **List-Focused** browser + right-pane waveform/RIFF or sub-graph topology preview, built-in synthetic Factory Sub-Graph Presets, and **`PreviewSession`** (`LIVE PREVIEW` banner rendered strictly on Browser; `Enter` commits as one undoable `Action`, `Esc` performs zero-trace rollback). |
| **Audio & MIDI Devices** | `gd` | `SplitPane` | Left-pane CPAL `AudioInventory` & hardware MIDI pickers (`AudioDiag`, `-12 dBFS` test tone) + right-pane live `MidiMonitor` stream & mapping table. |
| **Take Journal** | `gt` | `SplitPane` | **List-Focused** `.take.jsonl` session list + right-pane timeline highlights, replay, and offline WAV render actions. |
| **5-Tab `FileHub`** | `go` | `SplitPane` | **Keyboard-native 5-tab file manager** (`Recent`, `Projects`, `Save & Bundle`, `Export WAV/Stems`, `Import External`) backed by `HostIo::read_dir` (directory navigation, fuzzy filter, right-pane project/bundle/WAV metadata summary), with **`[F]`** strictly opt-in for the native OS file dialog. |

- **Dirty-State `Confirm` Guard:** Triggered before destructive transitions (`Quit`, `New`, `Open`, `Import`) whenever `document.dirty() == true`, offering **`Save & Continue [s]`**, `Discard`, and `Cancel` (`Esc`).

---

## 10. GPU Presentation Engine (`crates/gui`)

Cadence renders `WorkspaceView` onto Metal, Vulkan, DX12, or WebGPU through its textureless `skrifa` + `slug.wgsl` + `sdf_quad.wgsl` + `scope.wgsl` + `bloom.wgsl` pipeline, interleaving quads, anti-aliased curves, analytic vector text (`DrawCmd::Glyphs`), and vector micro-icons (`IconId`) in single-pass painter's order alongside a co-emitted `HitMap`. See **[Slug GPU Renderer](slug-gpu-renderer.md)** for the full byte-level GPU, typography, shader, and hit-testing contract.
