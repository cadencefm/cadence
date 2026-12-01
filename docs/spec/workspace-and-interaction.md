# Workspace Architecture, 4-Surface Interaction, Action Routing & GPU Presentation

This specification defines Cadence's headless controller (`crates/app`) and native GPU renderer (`crates/gui`): the Action-first declarative routing spine, the 4-Surface workspace law, the Compass Cluster and derived Score Ribbon, the `{h, j, k, l}`-free Radial-Chord grammar, the Jam performance overlay, Persistent Studio Docks, Floating Stage Glass sheets with the Modal Filter Law and `PreviewSession`, and the pure `wgpu` + `glyphon` GPU rendering architecture.

> **Related specifications:** [Unified Graph Model](graph-model.md) · [DSP & Audio Engine](dsp-and-audio-engine.md) · [Protocols & Persistence](protocols.md) · [Design Decisions](../design-decisions.md) · [Verification](../verification.md)

---

## 1. Unidirectional Presentation & Action-First Declarative Routing (`crates/app` -> `crates/gui`)

`App::workspace_view(&self, telemetry: &AudioTelemetry) -> WorkspaceView` projects an immutable, serialization-free snapshot of the current frame. All domain values, dB/Hz/pan/note labels, meter normalizations, and display enums are computed in `crates/app::view` (composing `cadence_core::dsp::*`) and exported via `cadence_app::view::prelude`:

```text
WorkspaceView
├── chrome: ChromeBarView           (title, dirty, Ctx › Hub › Cursor breadcrumb, echo bar,
│                                    transport, bpm, meter, active section/pass, cord/yank,
│                                    solo/record/MIDI badges, CPU, master L/R, footer_hints)
├── ribbon: ScoreRibbonView         (unrolled ScoreTimeline spans, B1/B9 bar markers, loop/volta,
│                                    playing vs focused context spans, cue, exact playhead)
├── cluster: ClusterGraphView       (Hero Hub + windowed N/S/W/E Satellites, overflow pills,
│                                    Bezier SmartWires, pulse orbs, inline Flash tags, ghosts)
├── drawer: Option<LeafDrawerView>  (PianoRoll | EnsembleStave | Curve | Waveform | SplitStrip |
│                                    DspVisualizer | ConsoleStrip | MacroStrip)
├── jam_hud: Option<JamHudView>     (chromatic piano, scale degrees, octave, velocity/accent, target)
├── radial: Option<RadialHaloView>  (focal anchor, title, SafeTag petals, bipolar gauges)
├── sheet: Option<SheetView>        (dual-pane floating modal: FilterList | TaggedForm + LivePreview)
└── confirm: Option<ConfirmView>    (dirty-state safety guard modal)
```

### 1.1 Action-First Single Routing Spine

- **Two Clean Command Currencies:**
  - **`Action`** (`crates/app/src/action.rs`, dispatched through `App::apply`): All musical domain, session, transport, and host mutations.
  - **`UiCommand`:** Pure-UI focus, drawer, sheet, radial, and confirmation transitions.
- **One Declarative Binding & Action Catalog (`crates/app`):** A single authoritative catalog derives all four surfaces automatically, guaranteeing parity by construction:
  1. **Key Router (`crates/app/src/router/`):** Dispatches modal key events without duplicating binding tables.
  2. **Typed `WorkspaceView.footer_hints`:** Projects exact context-sensitive hints for the active surface and sub-mode (`SculptRadial` vs. `ActionRadial`, `FilterList(ListFocused)` vs. `FilterList(QueryFocused)`, active Studio Dock, Cluster). `cadence-gui` contains **zero** hardcoded keybind or mode-hint prose.
  3. **Categorized `?` Help Sheet:** Renders searchable bindings grouped by category directly from the catalog.
  4. **Non-Ex Action Palette (`:` / `Ctrl+Shift+p`):** Lists ~65+ categorized typed actions (including `Quit`) with verified shortcut badges and zero Ex-command syntax (`:w`, `:undo`, etc. do not exist).
- **Typed `ModalStack` & Encapsulated `App`:** `Radial`, `Sheet`, and `Confirm` overlays live inside one typed `ModalStack` with centralized `Ctrl`/`Alt` modifier guards at the `FilterList` input gate. `App` internals are `pub(crate)` behind explicit host setters.
- **60 Hz View Caching & Input Coalescing:**
  - `App` and `LeafController` cache `(revision, live_hash) -> ScoreTimeline`, `(revision, center, active_section) -> SolvedCluster`, and `(node_id, sample_ptr, view_start, view_end, bins) -> WaveformPeaks` so steady-state 60 Hz redraws perform zero redundant graph walks or PCM rescans.
  - Consecutive queued `KeyEventKind::Repeat` events coalesce per frame with smooth hold acceleration (`1× -> 2× -> 4×`) and `1.5–2%` fine stepping on continuous linear/percent sliders, while undo coalescing breaks strictly on `KeyEventKind::Press`.

---

## 2. The 4-Surface Law

Every workflow in Cadence belongs to exactly one of four orthogonal visual surfaces:

| Surface | Mental Model | Visual Form | Strict Input Law |
| --- | --- | --- | --- |
| **1. Spatial Canvas (`Cluster` + `ScoreRibbon`)** | Primary workspace: topology, signal flow, roaming, song overview | Quiet `30 px` dot-matrix grid, `Ctx › Hub › Cursor` breadcrumb + echo bar, Hero Hub (`260×92 px`), compact Satellites (`204×52 px`), smooth `0.24` spring recenter | `hjkl` roam (frozen cluster), `HJKL`/`Enter` recenter, `Backspace` history back. `f`/`ff` stamps inline Flash `SafeTag` pills on cards (zero center occlusion). `a` reveals ghost attach slots strictly while armed. |
| **2. Focal Radial (`Halo`)** | Transient, zero-context-loss verb & parameter sculpting around the focal object | Soft workspace scrim (`0.45`) + open framed center around Hub/focus (never covering title or readout) + collision-free ring of `{h,j,k,l}`-free `SafeTag` petals with bipolar center ticks | `SafeTag` switches petal or triggers verb, `h/l` rotates ring, `k/j` (`K/J` coarse) sculpts, `=` exact value, `W` bind modulation, `Backspace` reset (clears `Option` to `inherit` on `Section`), `Esc` close. Footer hints distinguish **Sculpt** vs. **Action** radials. |
| **3. Persistent Studio Docks (`Drawer`)** | Live studio instruments & performance strips docked below the Cluster that stay open while roaming, playing, and sculpting | Auto-sized dock stacking cleanly above `;` Jam HUD:<br>• **`o` Node-Adaptive Leaf:** `PianoRoll`, `EnsembleStave`, `Curve`, `Waveform`, `SplitStrip` (on `Split`), and analytical `dsp::*` visualizers + isolated dry oscilloscope.<br>• **`gb` / `gm` Performance Docks:** persistent `ConsoleStrip` and persistent `MacroStrip`. | `Tab` toggles focus between Cluster and Dock. **Global leaders (`g`, `t`, `c`, `;`, `Space`, `:`/`Ctrl+Shift+p`, `?`) always pass through from non-text docks** (`gb -> gm -> ;` works directly without pressing `Tab` first). |
| **4. Floating Stage Glass (`Sheet` + `Confirm`)** | Strictly for external collections, session/app config, action discovery, and safety confirmations | Centered `70% × 68%` dual-pane modal (`gs` Browser with `PreviewSession`, `go` File Hub, `g,` Settings, `gd` Devices, `:`/`Ctrl+Shift+p` Action Palette, `?` Help, `gt` Take Journal) + compact `Confirm` dirty-state guard | **Modal Filter Law:** Browsers & Reference (`gs`, `go`, `?`, `gt`) start **List-Focused** (`j/k` rows, `1..9`/`h/l` tabs, `/` filter). Action Palette (`:`/`Ctrl+Shift+p`) starts **Query-Focused** (`↑/↓`, `Ctrl+n/p`, `Ctrl+j/k`, `Tab` select rows). `AUDITION` badge renders strictly on `Browser`. |

---

## 3. Surface 1 — Spatial Canvas (`ScoreRibbon` + `Cluster`)

### 3.1 Derived Score Ribbon
- Renders the deterministic `ScoreTimeline` produced by `walk_score(&Project)` across the top of the workspace, displaying `start_bar` markers (`B1`, `B9`), proportional bar widths bounded cleanly within `track.right()`, volta pass labels (`1/2`, `2/2`), pickup overlaps, active `c` cue highlights, and `t -> v` Vamp lock state.
- Visually distinguishes **playing** spans (emerald) from **focused context** spans (domain accent) and computes the playhead coordinate `ph_x` directly inside the active span's visual rectangle for exact synchronization across mixed time signatures.

### 3.2 Compass Cluster Layout (`ClusterSolver`)
Centers the active **Hero Hub (`260×92 px`)** on a quiet `30 px` dot-matrix grid with a `Ctx › Hub › Cursor` breadcrumb and echo bar, animating recentering smoothly (`0.24` spring) across four semantic compass sectors populated with compact **Satellites (`204×52 px`)**:
- **North (`k`):** Context parents — active/containing `Section`s, `Δ` base section, or parent `Group`.
- **West (`h`):** Upstream primary inputs (`Score` predecessors, `Events` sources, upstream `Audio` stages).
- **East (`l`):** Downstream consumers (`Events` transforms, `Split` pad chains, triggered `Poly`/DSP rigs, `Bus`es, `Master`, or `Section` active generators).
- **South (`j`):** Sidechain & cross-port inputs, `Control` modulators (`Macro`, `Curve`, `Lfo`, `Env`), and outgoing `Score` transitions.

### 3.3 Windowed Sectors, Stability Invariants & Wire Hygiene
1. **Windowed Sectors with Mathematical Corner-Collision Immunity:** Visible slot capacity is computed dynamically from the available `cluster_rect` (shrinking cleanly whenever a Studio Dock or Jam HUD opens). North and South rows stay strictly bounded inside `[west_col.right() + 24, east_col.left() - 24]`, making corner collisions impossible. Overflowing sectors render `▲ +N` / `▼ +M` / `◀ +N` / `▶ +M` pills and scroll their window smoothly so the focused card is always on screen.
2. **Frozen Topology During Roam:** Moving `focus_id` with `h/j/k/l` never mutates `center_id`, `active_section`, or any card's anchor position. Context and neighborhood recompute strictly on commit (`Enter`, `H/J/K/L`, `f`/`ff` flash-jump, `g` jump, or click).
3. **Canonical Sector Ordering:** Cards within each sector sort deterministically by `(KindRank, ScoreOrder, NodeId)`, indicating active section context with a `CTX` badge rather than reordering cards.
4. **Inline `f`/`ff` Flash Tags & On-Demand `a` Ghosts:** Pressing `f` (`ff` for 2-hop outer neighborhood) stamps `SafeTag` pills directly on cards on the `BaseFloat` layer with zero center halo occlusion. Ghost attach slots render strictly while `a` is armed.
5. **Wire Visual Hygiene:** Default neutral `Add +100%` audio/event pills stay hidden until focused (revealing `[w/i/x]` on focus); subtle dashed context/inheritance cords connect North `Group` and `Δ` `Section` cards; multi-wire anchors stagger cleanly along Hub edges; transport-synced pulse orbs animate strictly when `playing || audition_active`.

---

## 4. Surface 2 — Focal Radial (`Halo`) & Keyboard Grammar

### 4.1 `{h, j, k, l}`-Free Radial Invariant
All radial petals and flash-jump pills draw from `SafeTag` (`a..g, i, m..z` — excluding `h, j, k, l`) plus explicit punctuation slots where mapped (such as `,` for Settings in `g`). Every halo renders over a soft `0.45` workspace scrim with an open framed center around the Hub/focus (never covering its title or readout), bipolar center ticks on bipolar scales, and dynamic Sculpt vs. Action footer hints:
- **`h / l` (`Left / Right`):** Rotates selection counter-clockwise / clockwise around the ring.
- **`k / j` (`Up / Down`, `K / J` coarse `5×`):** Adjusts the active `Sculpt` petal via `ValueScale` (coalesced into one undo entry per gesture).
- **Petal tag letter:** Executes immediately on an `Action` petal (zero-latency 2-key chords like `g,`, `gd`, `tv`, `cd`), or switches petals without closing the halo on a `Sculpt` petal (`e -> c -> kkk -> r -> jj -> Esc`).

### 4.2 Complete Keymap & Chord Table

| Trigger | Scope | Action / Radial Petals |
| --- | --- | --- |
| `h j k l` / Arrows | Cluster / Dock | Roam cluster sectors (Cluster) or move step/pitch/point/pad cursor (Dock). |
| `H J K L` | Cluster / Dock | Step into sector + immediately recenter (Cluster); coarse `5×` / octave step (Dock). |
| `Enter` | Cluster / Dock | Recenter on neighbor; on Hub: unfold/fold `Group` (landing on entry `Split` when unfolding a kit) or toggle Node-Adaptive Leaf Dock; in Piano Roll: toggle note. |
| `Backspace` | Cluster / Radial | Pop navigation history stack (Cluster); reset active petal to `default_norm` (clears `Option` override to `inherit` on `Section`). |
| `Tab` | Workspace | Toggle focus between Cluster Graph and open Studio Dock (cycles target synth when Jam HUD is active). |
| `Space` | Global | Stops active audition when auditioning; otherwise toggles Play / Pause transport (active across radials, docks, and sheets). |
| **`;` / `Ctrl+Shift+j`** | Global | Toggle **Jam Performance HUD** (also reachable via `g -> p`). |
| **`f` + `SafeTag`** | Cluster | **Flash Jump:** Stamps inline `SafeTag` pills on visible cards (`ff` expands to 2-hop outer neighborhood). |
| **`e` -> Radial** | Node / Note / Slice | **Sculpt Radial Halo:** Blooms `ParamSpec` petals around the focused card, Piano Roll note, Curve point, or Sample slice. Inside ring: `=` exact value input (`"440Hz"`, `"-3dB"`), `Backspace` reset, **`W` (`Shift+W`)** Parameter Bind Radial (`[m]` Bind to `Macro`, `[c]` Attach `Curve`/`Lfo`, `[p]` Plug held Cord, `[i]` MIDI Learn). (`e -> b` on `Sampler` opens Sample Browser.) |
| **`w` -> Radial** | Neighbor / Hub | On neighbor (`focus != center`): blooms **Wire Sculptor** at Bezier midpoint (`Signal` Amount/Mode/Curve/Range, `Events` `EventRoute` Key/Vel/Choke/Transpose/Root, or `Score` `Next`/`LoopBack`/`VoltaPass`/`Pickup`, plus `[x]` Unplug). On Hub: opens compatible node/port wire picker to connect an existing node. |
| **`i` -> Radial** | Wire / Node | **Splice Inline:** Blooms domain-valid nodes (`Score`, `Events` incl. `Split` and all 16 `TransformOp`s, `Audio` incl. `AudioIn` and `BusRole::Return`), splits `A -> B` into `A -> New -> B`, centers `New`, and opens `e`. |
| **`a` + `h/j/k/l`** | Cluster | **Attach Sector:** Reveals on-demand ghosts while armed; blooms domain-valid generators, `Split`, `Transform`s, modulators, DSP, or presets in that compass slot and connects `SmartWire` atomically. |
| **`z` -> Radial** | Cluster | **Group Chord:** `[z]` Fold/Unfold `Group`, `[p]` Wrap into `Poly(8)` Group, `[g]` Wrap into `Visual` Group, `[a]` Toggle neighbor membership in Hub Group, `[n]` Pin parameter to Group macro ring, `[u]` Unwrap/dissolve Group container. |
| **`g` -> Radial** | Global | **Go & Surfaces:** Section jumps + `[m]` **MacroStrip** persistent dock, `[b]` **ConsoleStrip** persistent dock, `[s]` **Sample & Preset Browser** Sheet, `[d]` **Audio & MIDI Devices** Sheet, `[o]` **Project File Hub** Sheet, **`[,]` App Settings** Sheet, `[t]` **Take Journal** Sheet, `[p]` **Jam Performance HUD**. |
| **`c` -> Radial** | Global | **Cue Section:** Blooms unrolled `ScoreTimeline` section passes for quantized bar-boundary jump + `[x]` Clear Cue. |
| **`t` -> Radial** | Global | **Transport:** `[p]` Play/Pause, `[v]` **Vamp** (loop current section), `[f]` Follow playhead, `[u]` **Audition** focused node/subgraph, `[r]` **Record / Arm Capture**, `[b]` BPM (`sculpt`), `[s]` Global Swing (`sculpt`). |
| `m` / `s` | Focused Node | Toggle Mute/Bypass (`m`) or Solo (`s`) on focused node. |
| `y` / `p` | Global Register | **Share Cord:** `y` grabs live output cord; `p` plugs `SmartWire` into focused target/parameter. |
| `Y` / `P` | Global Register | **Clone & Attach:** `Y` yanks node/group blueprint; `P` duplicates an independent copy and wires it onto focused target. |
| `x` / `X` | Wire / Node | `x`: Unplug active `center <-> focus` wire. `X`: Dissolve focused node and heal upstream -> downstream wires (non-healing `DeleteNode` removes node + incident wires cleanly via Action Palette/host). |
| `u` / `U` | Global | Undo / Redo. |
| **`:` / `Ctrl+Shift+p`** | Global | Open **Non-Ex Action Palette** (Query-Focused fuzzy launcher for ~65+ actions incl. `Quit`). |
| **`?`** | Global | Open **Categorized Help & Keymap Reference** Sheet (List-Focused + `/`). |

---

## 5. Jam Performance Overlay (`JamHudView`)

Toggled via `;`, `g -> p`, or `Ctrl+Shift+j`, the **Jam HUD** docks a compact translucent performance strip along the bottom edge (below any active Studio Dock) while keeping the Cluster Graph, live oscilloscopes, and meters visible:

- **Target Resolution:** Routes live notes into the focused `Poly` / `Split` / DSP node (or downstream synth of the focused `Events` chain); `Tab` / `Shift+Tab` cycles playable targets.
- **Chromatic & Scale-Degree Keybeds:** Bottom & Home rows (`z s x d c v g b h n j m ,`) play a 13-key chromatic octave tracking exact `KeyEventKind::Release` for polyphonic gates; Number row (`1..8`) plays diatonic scale degrees (or triads/7ths via `Chord Latch` on `/`, `0`, `Ctrl+c`, `Alt+c`) in the active `Section`'s `ScaleSpec`.
- **Expressive Modifiers:** `<` / `>` shifts octave (`C0..C7`), `-` / `=` steps velocity (`10%..100%`), `Shift` or `'` fires full **Accent** velocity (`1.0`).
- **Live Capture:** When `Record` (`t -> r`) is armed during playback, Jam and hardware MIDI notes capture with sub-step `micro` offset and gate duration directly into the focused `Notes` node (or spawn and attach one automatically).

---

## 6. Surface 3 — Persistent Studio Docks (`Drawer`)

Persistent Studio Docks remain docked below the Cluster (and cleanly above the `;` Jam HUD), letting producers roam, play, and sculpt without losing live visual instrumentation.

- **Global-Leader Pass-Through Law:** `Tab` toggles focus between Cluster and Dock. Global leaders (`g`, `t`, `c`, `;`, `Space`, `:` / `Ctrl+Shift+p`, `?`) **always pass through** from non-text docks so fluid transitions like `gb -> gm -> ;` execute directly without pressing `Tab` first.

### 6.1 Node-Adaptive Leaf Docks (`o` / `Enter` on Hub)
1. **`PianoRollCanvas` (`Notes`, `Euclidean`) & `EnsembleStave` (`Section`):**
   - Step × pitch grid with scale-row shading, horizontal scrolling, `VEL` velocity lane, real meter bars, gate width bars, ratchet subdivisions (`2×..8×`), probability badges, Ghost Reference dots, and Note Radial (`e`).
   - Centered on a `Section`, renders the **Ensemble Phrase Stave** with dynamic lane height and synchronized playhead.
2. **`CurveCanvas` (`Curve`, `Env`):**
   - Interactive breakpoint editor (`h/l` point, `k/j` value, `e` Breakpoint Radial for `Value` and `SegmentShape`).
3. **`WaveformCanvas` (`Sampler` & Recorded Takes):**
   - Stereo `PEAK_BINS` waveform with horizontal pan/zoom, overview minimap, time/beat ruler, live voice playheads, live recording monitor, transient/grid slices (`dsp::slice::*`), undoable destructive buffer ops (`Trim`, `Normalize`, `Reverse`, `FadeIn`/`FadeOut`), and Region/Slice Radial (`e`).
4. **`SplitStrip` (`o` on `NodeBody::Split`):**
   - Projects outgoing `WirePayload::Events(EventRoute)` zone wires as an interactive pad/split strip displaying target pad name, key range (`C1`, `C2..B3`), velocity window, choke group badge (`C1..C8`), live hit LEDs, and instant single-key pad audition + `e` / `w` route sculpting.
5. **Adaptive DSP Visualizers (All DSP & Synth Nodes):**
   - Renders exact analytical plots and live scopes backed directly by `cadence_core::dsp::*` composing shared studio widgets: `Filter`/`Eq` frequency response (`ResponsePlot`), `Drive`/`LoFi` transfer curves, `Compressor`/`Limiter` transfer + `GrMeter`, `Resonator` 32-mode spectrum, `Vco`/`Noise`/`Chorus`/`Delay`/`Reverb` plots, plus an isolated dry per-voice `Oscilloscope` (`< 1e-4` silence floor + rising zero-crossing trigger lock).

### 6.2 Song-Wide Performance Docks (`gb` & `gm`)
6. **`ConsoleStrip` (`g -> b`):**
   - Persistent horizontal console bridge projecting all `NodeBody::Bus` nodes with fader, Pan, Width, input/output `StereoMeter` (`PeakHold`, `hot`/`clipped`), and Compressor/Limiter `GrMeter` bars (`h/l` bus select, `k/j` fader nudge).
7. **`MacroStrip` (`g -> m`):**
   - Persistent multi-macro performance strip projecting all `NodeBody::Macro` nodes with live modulated target summaries, direct `k/j` sculpting, `e` fine/exact editing, and 1-key MIDI Learn while remaining visible beneath the live Cluster.

---

## 7. Surface 4 — Floating Stage Glass (`Sheet` + `Confirm`) & Modal Filter Law

Floating Stage Glass (`70% × 68%`, capped at `980 × 620 px`, centered over a dimmed backdrop while playback continues) serves strictly for external collections, session/app config, action discovery, and dirty-state safety confirmations:

- **Sheets:**
  - `gs` **Sample & Sub-Graph Preset Browser** (`FilterList` + waveform/RIFF metadata or subgraph topology preview + **`PreviewSession`**).
  - `go` **Project File Hub** (`FilterList` + native OS file dialogs via `rfd` for Open, Save, Save Bundle, Export WAV/Stems, and External Import).
  - `g,` **App Settings** (`TaggedForm` backed by `ValueScale`, including `SegmentedChoice` supporting >3 options, Sample/Preset directories, theme/bloom, and project defaults).
  - `gd` **Audio & MIDI Devices** (`TaggedForm` backed by live CPAL `AudioInventory` output/input pickers, hardware MIDI port pickers, MIDI mapping table with delete, live MIDI Event Monitor, and `-12 dBFS` test tone).
  - `:` / `Ctrl+Shift+p` **Non-Ex Action Palette** (`FilterList` of ~65+ categorized typed actions including `Quit`, with shortcut badges derived from the single routing catalog).
  - `?` **Categorized Help & Keymap Reference** (`FilterList` derived from the single routing catalog).
  - `gt` **Take Journal** (`FilterList` to inspect, replay, and render `.take.jsonl` session recordings).
- **`Confirm` Guard:** Compact centered confirmation modal triggered before destructive actions (`Quit`, `New`, `Open`, `Import`) whenever `document.dirty() == true`.

### 7.1 Modal Filter Law (`FilterList`)
- **Browsers & Reference (`gs`, `go`, `?`, `gt`)** start **List-Focused**: `j/k` navigates rows, `1..9` / `h/l` switches category tabs, `/` enters live fuzzy filter mode, and `Esc` exits filter mode back to list focus before dismissing the sheet.
- **Action Palette (`:` / `Ctrl+Shift+p`)** starts **Query-Focused** for instant fuzzy launch: typing filters immediately while `Up/Down`, `Ctrl+n/p`, `Ctrl+j/k`, and `Tab` move row selection without leaving the query box; `Esc` drops to list-browse (or closes when the query is empty).
- **Modifier Guard:** Centralized `Ctrl`/`Alt` modifier checks at the `FilterList` gate prevent control chords from inserting characters into the filter input.

### 7.2 `PreviewSession` (Non-Destructive Live Preview + Zero-Trace `Esc` Rollback)
- Inside `gs` **Sample & Sub-Graph Preset Browser**, moving the cursor previews samples (through the dedicated Cue/Preview bus) or temporarily auditions subgraph presets in context via `PreviewSession`.
- Pressing `Enter` commits the selection cleanly as a single undoable `Action`; pressing **`Esc` performs a zero-trace rollback** restoring the exact prior graph, selection, and undo stack with zero residual side effects.
- The `AUDITION` status badge renders **strictly** on the `Browser` sheet.

---

## 8. GPU Rendering Architecture (`crates/gui`)

### 8.1 Strict Presentation Crate Boundary
- **`cadence-gui` has zero dependency on `cadence-core`.** All view models, pre-formatted dB/Hz/pan/note strings, normalized meter levels, analytical plot samples, and pure display enums cross the boundary strictly through `cadence_app::view::prelude`.

### 8.2 3-Layer `DisplayList` & Scoped Clipping (`crates/gui/src/display.rs`)
- **Three Ordered Painter Layers (`Base -> BaseFloat -> Overlay`):**
  1. **`Base`:** Workspace background, dot-matrix grid, Bezier wires, node cards, Score Ribbon, Studio Docks, Jam HUD, and base `glyphon` text.
  2. **`BaseFloat`:** Floating inline wire pills, `f`/`ff` Flash `SafeTag` badges, overflow pills, and port labels drawn cleanly above base text with optional selective bloom.
  3. **`Overlay`:** Soft workspace scrim, Focal Radial Halo, Floating Stage Glass `Sheet`, and `Confirm` modal rendered crisp and bloom-free above the scrim.
- **Scoped Scissor Clipping (`DisplayList::with_clip`):** `push_clip` and `pop_clip` are strictly private; every clipped region uses `DisplayList::with_clip(rect, |dl| ...)`, guaranteeing balanced clip stacks (`clip_depth() == 1` asserted at `begin_overlay()` and frame end) alongside 0/1-sample curve guards.

### 8.3 Lightweight 3-Pipeline `wgpu` + `glyphon` Engine (`crates/gui/src/gpu/`)
1. **Half-Resolution Selective Bloom (`bloom.wgsl`):** Optional half-res **`Rgba8Unorm`** selective emissive + 2-pass separable Gaussian bloom encoding linear emissive radiance `[0.0, 2.0]` scaled by `0.5` (`4 B/px`, zero full-resolution offscreen targets), controlled by `theme.glow.bloom_strength`.
2. **Direct Single-Pass Geometry (`sdf_quad.wgsl`, `scope.wgsl`):** Anti-aliased rounded/bordered/gradient SDF `QuadInstance`s and `CurveVertex` strokes/fills rendered directly onto the swapchain surface.
3. **Additive Bloom Composite + Hermetic HiDPI Text (`glyphon`):** Hardware-additive bloom composite, embedded `JetBrains Mono` Regular (400) + Bold (700) with programming ligatures disabled (`calt`/`liga`/`clig`/`dlig` off), zero OS font fallback, generation-swept `TextBufferCache`, and bloom-free `Overlay` pass.

### 8.4 Semantic Polarity-Aware `&Theme` & Shared Studio Widgets (`crates/gui/src/{theme.rs, widgets/}`)
- **Zero hardcoded RGBA/hex literals outside `crates/gui/src/theme.rs`** (`CadenceDark`, `MidnightNeon`, `StudioLight`).
- **Semantic Polarity-Aware Helpers:** `tint_surface`, `pill_colors`, `row_colors`, `focus_ring`, `scrim`, and `grid_line` produce consistent, legible contrast across both dark and light themes.
- **Reusable Studio Widgets:** `StereoMeter` (single unified dB threshold scale), `GrMeter`, `Oscilloscope` (`< 1e-4` silence floor + rising zero-crossing trigger lock), `ResponsePlot`, and `ControlRow` are composed uniformly across docks, DSP visualizers, and sheets.
