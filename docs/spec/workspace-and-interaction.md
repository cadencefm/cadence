# Cluster Workspace, Radial Chords, Composable Sheets, Jam HUD & GPU Presentation

This specification defines Cadence's headless controller (`crates/app`) and native GPU renderer (`crates/gui`): the unidirectional `WorkspaceView -> DisplayList -> wgpu` pipeline, the Compass Cluster workspace and derived Score Ribbon, the `{h, j, k, l}`-free Radial-Chord grammar, the Jam performance overlay, adaptive in-context Leaf Drawers, and the composable dual-pane `Sheet` modal system.

> **Related specifications:** [Unified Graph Model](graph-model.md) · [DSP & Audio Engine](dsp-and-audio-engine.md) · [Protocols & Persistence](protocols.md) · [Design Decisions](../design-decisions.md) · [Verification](../verification.md)

---

## 1. Unidirectional GPU Presentation Contract (`crates/app` -> `crates/gui`)

`App::workspace_view(&self, telemetry: &AudioTelemetry) -> WorkspaceView` projects an immutable, serialization-free snapshot of the current frame:

```text
WorkspaceView
├── chrome: ChromeBarView           (title, dirty, transport, bpm, meter, active section/pass,
│                                    cord/yank registers, solo/record/MIDI badges, CPU, master L/R)
├── ribbon: ScoreRibbonView         (unrolled ScoreTimeline spans, loop/volta markers, cue, playhead)
├── cluster: ClusterGraphView       (Hub + North/South/West/East cards, Bezier SmartWires, pulses, ghosts)
├── drawer: Option<LeafDrawerView>  (PianoRoll | EnsembleStave | Curve | Waveform | ConsoleStrip)
├── jam_hud: Option<JamHudView>     (chromatic piano, scale degrees, octave, velocity/accent, target rig)
├── radial: Option<RadialHaloView>  (focal anchor, title, SafeTag petals, normalized gauges)
└── sheet: Option<SheetView>        (dual-pane floating modal: FilterList | TaggedForm + LivePreview)
```

### GPU Rendering Invariants (`crates/gui/src/{display.rs,gpu,theme.rs}`)
- **Single painter-ordered `DisplayList`:** Rounded/bordered/gradient SDF `QuadInstance`s and anti-aliased `CurveVertex` strokes/fills emit into one `Vec<DrawCmd>` across `base` and `overlay` layers with strictly balanced `push_clip(rect)` / `pop_clip()` scissor stacks.
- **3-stage HDR `wgpu` + `glyphon` pipeline:**
  1. Main + selective emissive MRT pass (`sdf_quad.wgsl`, `scope.wgsl`) into an `Rgba16Float` target.
  2. Half-resolution separable Gaussian phosphor bloom (`bloom.wgsl`) scaled by `theme.glow.bloom_strength`.
  3. Hermetic `JetBrains Mono` Regular (400) + Bold (700) text pass (`glyphon`) with programming ligatures disabled (`calt`/`liga`/`clig`/`dlig` off) and zero OS font fallback.
- **Strict `&Theme` Tokenization:** Zero hardcoded hex/RGBA colors exist outside `crates/gui/src/theme.rs` (`CadenceDark`, `MidnightNeon`, `StudioLight`).

---

## 2. Primary Workspace: Score Ribbon + Compass Cluster

### 2.1 Derived Score Ribbon
- Renders the deterministic `ScoreTimeline` produced by `walk_score(&Project)` across the top of the workspace, showing proportional bar widths, volta pass labels (`1/2`, `2/2`), pickup overlaps, active `c` cue highlights, `t -> v` Vamp lock state, and the live playhead needle.

### 2.2 Compass Cluster Layout (`ClusterSolver`)
Centers the active Hub node (`center_id`) and populates four semantic compass sectors around it:
- **North (`k`):** Context parents — active/containing `Section`s, `Δ` base section, or parent `Group`.
- **West (`h`):** Upstream primary inputs (`Score` predecessors, `Events` sources, upstream `Audio` stages).
- **East (`l`):** Downstream consumers (`Events` transforms, triggered `Group`/`Dsp` rigs, `Bus`es, `Master`, or `Section` active generators).
- **South (`j`):** Sidechain & cross-port inputs, `Control` modulators (`Macro`, `Curve`, `Lfo`, `Env`), and outgoing `Score` transitions.

### 2.3 Three Hard Cluster Stability Invariants
1. **Frozen Topology During Roam:** Moving `focus_id` around the cluster with `h/j/k/l` **never** mutates `center_id`, `active_section`, or any card's layout position. Context and neighborhood recompute strictly upon commit (`Enter`, `H/J/K/L`, `f` flash-jump, `g` jump, or mouse click).
2. **Canonical Sector Ordering:** Cards within each sector sort strictly by `(KindRank, ScoreOrder, NodeId)` — never by recency or cursor history. Active section context is indicated via a `CTX` badge rather than reordering cards.
3. **Spacious Cards & Corridors; Radial Details:** Node cards remain uncluttered (title, domain accent rail, Mute `M` / Solo `S` / `⊞ GRP` badges, compact read-only parameter summary, and live progress/meter underline) separated by wide adaptive Bezier wire corridors (`>= 100 px`) so inline wire modifier pills never collide with cards.

---

## 3. Modal Keyboard Grammar & Radial-Chord System

### 3.1 `{h, j, k, l}`-Free Radial Invariant
All radial petals and flash-jump pills draw from `SafeTag` (`a..g, i, m..z` — excluding `h, j, k, l`) plus explicit punctuation slots where mapped (such as `,` for Settings in `g`). Consequently, inside **every** radial halo:
- **`h / l` (`Left / Right`):** Rotates selection counter-clockwise / clockwise around the ring.
- **`k / j` (`Up / Down`, `K / J` coarse `5×`):** Adjusts the active `Sculpt` petal's value up/down via `ValueScale` (coalesced into one undo step per continuous gesture).
- **Any petal tag letter:**
  - On an **`Action`** petal: executes immediately and closes the halo (enabling zero-latency blind 2-key chords like `g,`, `gd`, `tv`, `cd`).
  - On a **`Sculpt`** petal: switches directly to that petal **without exiting the halo**, enabling multi-parameter sculpting chains (`e -> c -> kkk -> r -> jj -> d -> k -> Esc`).

### 3.2 Complete Keymap & Chord Table

| Trigger | Scope | Action / Radial Petals |
| --- | --- | --- |
| `h j k l` / Arrows | Cluster / Drawer | Roam cluster sectors (Cluster) or move step/pitch/point cursor (Drawer). |
| `H J K L` | Cluster / Drawer | Step into sector + immediately recenter (Cluster); coarse `5×` / octave step (Drawer). |
| `Enter` | Cluster / Drawer | Recenter on neighbor; on Hub: unfold/fold `Group` or toggle Leaf Drawer; in Piano Roll: toggle note. |
| `Backspace` | Cluster / Radial | Pop navigation history stack (Cluster); **reset active petal to `default_norm`** (inside `e`/`w` radial). |
| `Tab` | Workspace | Switch keyboard focus between Cluster Graph and open Leaf Drawer (cycles target synth when in Jam HUD). |
| `Space` | Global | Play / Pause transport (remains active inside all radials, drawers, and sheets). |
| **`;` / `Ctrl+Shift+j`** | Global | Toggle **Jam Performance HUD** (also reachable via `g -> p`). |
| **`f` + `SafeTag`** | Cluster | **Flash Jump:** Stamps deterministic `SafeTag` pills on visible cluster cards; pressing tag centers it (`f f` expands to 2-hop outer neighborhood). |
| **`e` -> Radial** | Node / Note / Slice | **Sculpt Radial Halo:** Blooms `ParamSpec` petals right around the focused card, Piano Roll note, Curve point, or Sample slice. Inside ring: `=` opens inline exact value string input (`"440Hz"`, `"-3dB"`), `Backspace` resets to default, and **`W` (`Shift+W`)** opens the **Parameter Bind Radial** (`[m]` Bind to new/existing `Macro`, `[c]` Attach `Curve`/`Lfo`, `[p]` Plug held Cord, `[i]` **MIDI Learn** hardware CC/encoder). (`e -> b` on `Sampler` opens Sample Browser Sheet.) |
| **`w` -> Radial** | Neighbor / Hub | On neighbor (`focus != center`): blooms **Wire Sculptor** at Bezier midpoint (`[a]` Amount, `[m]` Mode `Set/Add/Mul`, `[c]` Curve `Lin/Exp/S`, `[r]` Range, `[x]` Unplug). On Hub: blooms compatible sources/ports to wire. |
| **`i` -> Radial** | Wire / Node | **Splice Inline:** Blooms domain-valid node kinds (`Score` / `Events` / `Audio`), splits wire `A -> B` into `A -> New -> B`, centers `New`, and opens its `e` radial. |
| **`a` + `h/j/k/l`** | Cluster | **Attach Sector:** Blooms domain-valid generators, modulators, or downstream processors/presets in that compass slot and connects `SmartWire` atomically. |
| **`z` -> Radial** | Cluster | **Group Chord:** `[z]` Fold/Unfold `Group`, `[p]` Wrap into `Poly(8)` Group, `[t]` Wrap into `Kit` Group (`k` also accepted as a convenience alias), `[g]` Wrap into `Visual` Group, `[a]` Toggle neighbor membership in Hub Group, `[n]` Pin parameter to Group macro ring, `[u]` Unwrap/dissolve Group container. |
| **`g` -> Radial** | Global | **Go & Surfaces:** Section jumps + `[m]` **Macros** overview, `[b]` **Console Meter Strip** drawer, `[s]` **Sample & Preset Browser** Sheet, `[d]` **Audio & MIDI Devices** Sheet, `[o]` **Project Open/File** Sheet, **`[,]` App Settings** Sheet, `[p]` **Jam Keyboard** HUD. |
| **`c` -> Radial** | Global | **Cue Section:** Blooms unrolled `ScoreTimeline` section passes for quantized bar-boundary jump + `[x]` Clear Cue. |
| **`t` -> Radial** | Global | **Transport:** `[p]` Play/Pause, `[v]` **Vamp** (hold loop on current section), `[f]` Follow playhead, `[u]` **Audition** focused node/subgraph, `[r]` **Record / Arm Capture** (MIDI notes/CCs or hardware audio input), `[b]` BPM (`sculpt`), `[s]` Global Swing (`sculpt`). |
| `m` / `s` | Focused Node | Toggle Mute/Bypass (`m`) or Solo (`s`) on focused node. |
| `y` / `p` | Global Register | **Share Cord:** `y` grabs live output cord from focused node; `p` plugs `SmartWire` into focused target/parameter. |
| `Y` / `P` | Global Register | **Clone & Attach:** `Y` yanks node/group blueprint; `P` duplicates an independent copy and wires it onto focused target. |
| `x` / `X` | Wire / Node | `x`: Unplug active `center <-> focus` wire. `X`: **Dissolve** focused node and heal its upstream wire directly into downstream targets. |
| `u` / `U` / `:` / `?` | Global | Undo / Redo / `:` Command & Exact-Action Sheet / `?` Searchable Keymap & Chord Sheet. |

---

## 4. Jam Performance Overlay (`JamHudView`)

Toggled via `;`, `g -> p`, or `Ctrl+Shift+j`, the **Jam HUD** docks a compact translucent performance strip along the bottom edge while keeping the Cluster Graph, live oscilloscopes, and meters visible:

- **Target Resolution:** Routes live notes into the focused `Poly`/`Kit`/`Dsp` node (or downstream synth of the focused `Events` chain); `Tab` / `Shift+Tab` cycles playable synth/kit targets in the project.
- **Chromatic & Scale-Degree Keybeds:**
  - **Bottom & Home Rows (`z s x d c v g b h n j m ,`):** 13-key chromatic octave starting at active Jam octave (`C`..`C+1`), tracking exact `KeyEventKind::Release` for polyphonic gate length.
  - **Number Row (`1..8`):** Triggers diatonic scale degrees (or diatonic triads/7ths when `Chord Latch` is cycled via `/`, `0`, `Ctrl+c`, or `Alt+c`) resolved through the active `Section`'s `ScaleSpec`.
- **Expressive Modifiers:**
  - **`<` / `>` (`Shift+,` / `Shift+.`):** Shift Jam octave down / up (`C0..C7`).
  - **`-` / `=`:** Step base velocity (`10%..100%`).
  - **`Shift` (held with note) or `'` (Accent toggle):** Fires full **Accent** velocity (`1.0`, triggering `AcidLadder` accent snap and velocity-modulated ports).
- **Live Capture Integration:** When `Record` (`t -> r`) is armed during playback, Jam notes and hardware MIDI notes record with sub-step `micro` offset and gate duration directly into the focused `Notes` node (or spawn and attach a fresh `Notes` node if playing a bare synth).

---

## 5. Adaptive In-Context Leaf Drawers (`o` / `Enter`)

A **Leaf Drawer** stays docked below the Cluster Graph and **adapts automatically as `center_id` changes**, preserving spatial graph context while editing fine-grained node contents:

1. **`PianoRollCanvas` (`Notes`, `Euclidean`, and `Section` Synchronized Ensemble Stave):**
   - Step × pitch grid rendering velocity opacity, gate width bars, ratchet subdivisions (`2×..8×`), probability badges, and **Ghost Reference** dots from sibling rhythm anchors in the active `Section`.
   - Pressing **`e`** on any step blooms the **Note Radial** right around that note (`[v]` Velocity, `[g]` Gate, `[p]` Probability, `[r]` Ratchet, `[o]` Octave, `[m]` Micro-timing, `[s]` Slide, `[c]` Chord Voicing) using the exact same `RadialHalo` renderer.
   - When centered on a `Section`, `o` renders the **Ensemble Phrase Stave** (all active section generators stacked on a shared 16-step timeline for pocket alignment).
2. **`CurveCanvas` (`Curve`, `Env`, `Filter`/`Eq` analytical transfer responses):**
   - Breakpoint editor (`h/l` point, `k/j` value, `e` Breakpoint Radial for `[v]` Value, `[s]` Shape `Hold/Lin/Smooth/Exp`) overlaid on exact `cadence_core::dsp::*` transfer curves.
3. **`WaveformCanvas` (`Sampler` & Recorded Audio Takes):**
   - Stereo `PEAK_BINS` waveform, live voice playheads, transient/grid slice markers (`dsp::slice::*`), undoable destructive buffer ops (`Trim`, `Normalize`, `Reverse`, `FadeIn`/`FadeOut`), and `e` Region/Slice Radial (`[s]` Start, `[n]` End, `[r]` Root MIDI, `[f]` Loop/Xfade).
4. **`ConsoleStrip` (`g -> b`):**
   - Horizontal meter/fader bridge projecting all `NodeBody::Bus` nodes (`PeakHold`, `hot`/`clipped` flags, Compressor/Limiter GR bars, `h/l` bus select, `k/j` fader nudge).

---

## 6. Composable Dual-Pane `Sheet` Modal System (`SheetView`)

Workflows that browse external collections or configure session/application state (**App Settings `g -> ,`**, **Audio & MIDI Devices `g -> d`**, **Sample & Sub-Graph Preset Browser `g -> s` / `e -> b`**, **Project Open / Save / Export `g -> o` / `:`**, and **Help `?`**) do **not** use the persistent node drawer. Instead, they share **one composable floating `Sheet` engine** (`crates/app/src/sheet.rs`, `crates/gui/src/widgets/sheet.rs`):

```
┌──────────────────────────────────────────────────────────────────────────────┐
│  SETTINGS (g,)     [1] Theme & UI   [2] Audio I/O   [3] MIDI   [4] Defaults  │
├────────────────────────────────────────┬─────────────────────────────────────┤
│  [o] Output Device    ▸ CoreAudio DAC  │  LIVE AUDIO TELEMETRY               │
│  [s] Sample Rate      ◂ 48 000 Hz ▸    │  Out L/R  ████████████░░░░  -4.2 dB │
│  [b] Buffer Size      ◂ 128 frames ▸   │  In  L/R  █████░░░░░░░░░░░ -18.0 dB │
│  [i] Input Device     ▸ Built-in Mic   │  Callback 2.67 ms · 0 xruns · READY │
│  [m] Input Monitor    ◂ Auto (Armed) ▸ │                                     │
│  [n] Latency Trim     ━━━●━━━  0.0 ms  │  [t] Trigger -12 dBFS Test Tone     │
└────────────────────────────────────────┴─────────────────────────────────────┘
```

### 6.1 Composable Architecture (`55%` Interactive Pane | `45%` Live Preview Pane)
Centered Floating Stage Glass (`70% × 68%` viewport, capped at `980 × 620 px`) over a dimmed backdrop while audio playback continues uninterrupted:

1. **Header & Tabs:** Category tabs switch via `1..9` or `H / L` (`Shift+Left/Right`); `Esc` dismisses cleanly.
2. **Left Interactive Pane (`SheetBody`):**
   - **`SheetBody::TaggedForm` (Settings `g -> ,`, Devices `g -> d`, Export `:export`, Song Meta):**
     - Composed from declarative `FormRow { tag: SafeTag, label, control: FormControl }` items backed directly by `ValueScale` (`Toggle`, `SegmentedChoice`, `ContinuousBar`, `PopupList`, `TextPath`).
     - **Chorded Row Focus:** Pressing **any row's `SafeTag` letter** jumps straight to that setting in 1 keystroke (no `Tab`-cycling through a dozen fields!), while `j / k` walks rows and `h / l` (or `Enter`) modifies the focused control with live hot-apply to `UserConfig` / `AudioRuntime`.
   - **`SheetBody::FilterList` (Sample Browser, Sub-Graph Preset Picker, Project File Hub, `:` Action/Command Palette, `?` Help):**
     - Immediate type-to-filter fuzzy search bar at top (`Up/Down` or `Ctrl+j/k` moves selection without leaving the search input; `Tab` switches roots `Project` / `Factory` / `User`).
3. **Right Context & Diagnostic Pane (`SheetPreview`):**
   - **Sample Browser:** Full stereo `PEAK_BINS` waveform + RIFF `smpl`/`inst` metadata card (`Sample Rate`, `Root MIDI`, `Loop`, `Slices`) + toggleable **Auto-Audition** on cursor movement (`Ctrl+a` toggle, `Ctrl+Space` replay).
   - **Sub-Graph Preset Browser:** Mini topological card previewing the preset's nodes, ports, and exposed `Group` macros before insertion.
   - **App Settings (`g -> ,`) & Devices (`g -> d`):**
     - *Theme & UI:* Live theme palette & bloom preview (`CadenceDark`, `MidnightNeon`, `StudioLight`, top-bar CPU/meter toggles, default BPM/key/scale).
     - *Audio I/O:* Live input/output stereo meters, active stream status, effective buffer latency in `ms`, input channel mode (`Stereo` / `MonoLeft` / `MonoRight`), monitor policy (`Off` / `Auto` / `On`), latency trim (`±250 ms`), and test-tone audition.
     - *MIDI & Sync:* Live scrolling **MIDI Event Monitor** (incoming Note/CC/PitchBend stream), controller profile selector (`generic`, `standard_cc`, `minilab3_daw`, or custom `.midi.json`), encoder mode (`Abs` / `Rel±` / `Rel64`), and active `Macro` / parameter MIDI bindings table.
