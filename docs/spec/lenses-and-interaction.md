# Lenses, Direct Manipulation & Interaction Contract

This specification defines Cadence's workspace model, interaction grammar, pointer and keyboard contracts, composable overlay tiers, and the strict boundary between `cadence-app` (session controller) and `cadence-gui` (GPU renderer and pointer input). Visual styling, elevation, scaling, and widget anatomy live in [Design System](design-system.md).

> **Related specifications:** [Architecture](../../ARCHITECTURE.md) · [Design System](design-system.md) · [Arrangement Space](arrangement-space.md) · [Material & Timing](material-and-timing.md) · [DSP & Audio Engine](dsp-and-audio-engine.md)

---

## 1. Modeless Bimanual Philosophy

Cadence is a **modeless, bimanual direct-manipulation studio** combining pointer precision (right hand) with stationary ergonomic left-hand chords and context pies (left hand):

- **Two base workspace modes only:**
  1. **`Normal` (Studio):** Permanently live direct-manipulation canvas. Every note, clip, dial, fader, curve handle, cable, send, and rail is immediately interactive via pointer or hover-first verbs — with zero modal "Edit" or "Insert" mode barrier.
  2. **`Jam`:** Live performance QWERTY-instrument and scene-launch layer (`Cmd/Ctrl+J` or `G` Pie), locking live section/lane launching and a 13-key chromatic piano onto the keyboard.
- **Hover-first, selection-second:** Left-hand contextual verbs (`Q` Pie, `R` Rename, `D` Duplicate, `X` Delete, `W` Mute/Bypass, `S` Solo, `A` Audition, `M` MIDI Learn, `0` Reset, `E` Exact Value) operate on the **hovered entity** under the pointer when present, falling back cleanly to the focused Lens's selection when keyboard-driven.
- **Zero-modal creation:** Everyday musical sketching never opens multi-pane form wizards. Creation happens directly on the canvas or rail and commits in a single undoable transaction.

---

## 2. BSP Tiled Workspace & Self-Contained Lenses

The workspace is a **binary space partition (BSP) tiling tree** of freely dockable, resizable, zoomable, and pinnable **Lenses**:

- **Workspace Presets:** Top-bar quick presets (`Compose`, `Sound Design`, `Mix`, `Song Map`) configure ergonomic multi-Lens layouts; users can split, drag-dock (snap zones: Left, Right, Top, Bottom, Swap), resize shared split edges, maximize/unmaximize, pin, or close any tile.
- **`Follow` vs. `Pin`:** Every inspectable Lens carries an explicit `[Follow | Pin]` state:
  - **`Follow` (default):** Automatically retargets to the active musical context when selecting a clip, lane, node, rack, or section in another tile (e.g., clicking a placement in Arrange updates a following Pattern Lens and Rack Lens).
  - **`Pin`:** Locks the Lens to its current `EntityRef` regardless of focus changes elsewhere, enabling side-by-side comparison and cross-tile patching/modulation.
- **Self-contained Lens state:** Each open tile owns its own typed viewport, scroll offset, zoom factors, active sub-tab, collapsible rail flags (`[Tree]`, `[§ Form]`), and local selection. Focusing a different tile never unpacks or overwrites global controller fields.
- **Uniform `FocusContext` / `HoverContext`:** Every Lens reports `{ entity: Option<EntityRef>, param: Option<ParamRef>, musical_scope }` so global verbs, MIDI Learn, audition, and status-bar hover echo work uniformly across all Lenses.

### Authoritative Lens Catalog

| Lens | Target / Role | Key Capabilities |
| :--- | :--- | :--- |
| **Arrange** | Song timeline (`BarMap` + Sheets) | Multi-sheet placements (`Song`, `§ Section`, `‡ Instance`, `Live`), collapsible `§ Form` rail, lane headers with `[M]`/`[S]`/`+ Lane`, double-click create-and-place, marquee selection, drag move/resize/duplicate. |
| **Pattern** | Musical `Node` (`Notes`, `Rhythm`, `Values`, `Euclidean`, `Apply`, `Variation`) | Collapsible `MATERIAL` Tree rail (`+ New`, `+ Branch`, live fan-out badges), pill piano roll with quantized gate-dot drag, sub-step micro-timing, `VEL` lane, upstream transform controls bar, opt-in `Phrase Bloom` halo. |
| **Rack** | Any `Rack` (`Voice`, `Bus`, `Return`, `Master`) | Unified **Macro Circuit** (modular blocks with live 2D plots, pinned dials, border-pin wiring) + single-click **Drill-In** full module stage, **Zones** key/velocity/choke map (for Voice Racks), and terminal **`Out`** strip. |
| **Mixer** | All Racks side by side | Horizontal console projection of every Rack's `Out` strip (faders with `+6 dB` headroom, pan, pre/post meters, `[M]`/`[S]`, sends, quick FX/processor chips, selective routing wires on selected/hovered strip). |
| **Sample** | `Sampler` module waveform & asset | Cached multi-resolution peak/RMS waveform, draggable crop/loop/slice handles, transient/grid slicing, slice-to-kit, live audio input monitor, and undoable offline WAV edits (`Trim`, `Normalize`, `Reverse`, `Fade In`, `Fade Out`). |
| **Macros** | Song Macros `M1..M8` | 8 hero rotary dials with binding lists, inverted-range bars, drag-to-bind wire authoring, and live modulation feedback. |
| **Bank** | Shared Material & Launchpad | Reusable named/multi-referenced `Node` catalog, Section switcher, and quantized Lane Launchpad with Staging (`S`) and `Keep`. |
| **Graph** | Project Signal & Composition Graphs | Interactive multi-column cable graph toggling between **Signal Graph** (Rack audio/send/duck/modulation topology) and **Composition Graph** (Node sources, chains, lanes, and Voice Racks). |
| **Take** | Armed `.take.jsonl` performance score | Bar-grid performance timeline, visual range selection, bar-range Keep back into Song/Instance sheets, and guarded Discard. |
| **Devices** | Hardware `Audio \| MIDI` | Output/input audio interface, sample rate, buffer size, input monitoring, MIDI port routing, controller profile, pad monitor, and MIDI mapping table. |
| **Output** | Master output scope & telemetry | Real-time stereo oscilloscope, pre/post Master meters, phase correlation, peak hold, and clip clear. |
| **Entity Inspector** | Focused `Section` / `Placement` / `Lane` | Focused conductor/voice slots, phase clock, context mode (`Follow`/`Own`/`Instance`), exceptions, and Conductor Orbit preview. |

---

## 3. Direct Manipulation, Pointer Contract & Zero-Modal Creation

### 3.1 `FrameView` + `HitMap` → `PointerOp` Boundary
- `cadence-gui` renders each frame strictly from immutable `(&FrameView, &Theme)` and co-emits typed `HitTarget` geometry into `HitMap` (exact clip-respecting, layer-ordered hit testing).
- Pointer click, double-click, hover, wheel/trackpad scroll, pinch-zoom, and drag sessions live in modular per-domain pointer handlers inside `cadence-gui` that read **strictly from `FrameView` + `HitMap`** — never peeking into internal `App`, `Project`, or `ViewState` fields.
- Every state change crosses into `cadence-app` via typed **`PointerOp`** / command entry points, bracketed by explicit drag-session begin/end calls so continuous drags (knob turn, fader slide, note move/resize, breakpoint sculpt, cable amount) coalesce into **one atomic undo step** (or one live-value ride when driven by automation).
- **Single constant table:** Drag sensitivities, deadzones, slop radii, zoom step factors, and stepped-control increments live in one authoritative table (scaled by `ui_scale` for screen-space distances). Domain limits (velocity floor, note gate bounds, tempo/MIDI ranges) come directly from `cadence-core` constants.

### 3.2 Trackpad, Scroll & Zoom Ergonomics
- **Scroll scrolls viewports — never jumps selection cursors.** Wheel and two-finger trackpad deltas scroll the hovered scrollable pane directly (without requiring a prior click or pane-focus toggle), with axis-lock deadzones preventing diagonal bleed between horizontal strip scrolling and vertical parameter scrolling.
- **Zoom anchors cleanly under the pointer:** Horizontal and vertical zoom (`Cmd/Ctrl + Wheel`, trackpad pinch, or zoom chords) anchor around the hovered time/pitch coordinate; `F` fits the active viewport cleanly.
- **Fine precision & reset:** Holding `Shift` during any continuous drag engages `0.1×` fine precision; `Alt+Click` (or `0` on hover) resets any parameter to its `ParamSpec` default or releases a live value.

### 3.3 Zero-Modal Creation & Direct Quantization

| Musical Intent | Direct Primary Gesture | Secondary / Power Path |
| :--- | :--- | :--- |
| **Create & place Pattern** | **Double-click** empty Arrange lane → creates bar/section-length `Notes` node, places it there, and focuses it in Pattern (1 atomic undo). | `Q` / `Right-Click` empty lane → `New Pattern Here` / `Place Existing…` |
| **Add Lane + Voice Rack** | Click **`+ Lane`** at bottom of Arrange lane gutter → creates a ready-to-play Lane + default Voice Rack in 1 click. | Preset Browser / Action Palette |
| **Create / Branch Material** | Click **`+ New`** (root material) or **`+ Branch`** (non-destructive child transform/variation) in Pattern `MATERIAL` rail. | `Q` Material Pie |
| **Paint & resize Note** | **Click-drag** empty Piano Roll paints a step-quantized note; **dragging the right-edge gate dot** snaps gate to grid increments (`0.25` / `0.5` / `1.0` step); hold `Alt` (or `Shift` `0.1×` fine) for free continuous gate. | `Q` Note Pie → `Gate` sculpt / `=` exact |
| **Quantize Notes** | **`Q` / `Right-Click`** in Pattern `Notes` → **`Quantize`** (`Snap Start`, `Snap Gate`, `Quantize Both`) on hovered note, marquee selection, or whole pattern. | Action Palette `Quantize` |
| **Rename any entity** | Press **`R`** (or radial `Rename`) → single-line `InlineRename` popover with select-all highlight (`Enter` commits, `Esc` cancels). | — |
| **Patch / Bind Modulation** | Drag from any Rack output port to an input port (or cross-tile from a Macro, `Values` node, or Rack `LFO`/`Env` onto any target dial/fader) → atomic link/cable commit. | `Q` / `Right-Click` any control → `Bind` sub-ring |

---

## 4. Dwell-Free Capsule Radials & Phrase Bloom

### 4.1 Dwell-Free Marking & Sculpt Radial
Invoked via **`Right-Click` / `Right-Hold`** or ergonomic left-hand keys (**`Q`** contextual entity/control pie, **`G`** Go/Lens pie, **`T`** Transport/Capture pie, **`V`** View/Zoom pie, **`Z`** Layout pie):

- **Hold-aim-release (marking menu):** Holding the trigger aims sectors with zero dwell delay and fires the aimed action on release; retreating inside the scaled center deadzone cancels cleanly without mutating state.
- **Quick tap parks open:** A brief tap parks the radial open for deliberate clicking, scrolling, or sub-ring navigation (with a clickable center `[←]` Back button on sub-rings).
- **Deliberate Sculpt petals:** Dragging *across* a parameter petal never auto-mutates or locks it; adjusting a Sculpt petal requires deliberate `Left-Drag` (or `=` for inline exact entry right in the radial Crown, `Alt+Click` to reset, `Right-Click` to open its `Bind` sub-ring).
- **Unified `ParamSpec` & `EntityRef` dispatch:** Radial builders query entity/parameter metadata directly instead of duplicating formatting, clamping, or action wiring.

### 4.2 Opt-In `Phrase Bloom` Continuation Halo
Toggled via Pattern's `[Bloom]` pill or `Middle-Click` on editable `Notes` patterns. Maps musical continuations onto the stationary left-hand cluster (`W E R T` ascending intervals, `S D F G` descending intervals, `A` repeat, `X` rest, `1..4` durations, `.` dotted, `Z` voicing cycle) for fast one-handed melodic sketching without entering a separate modal state.

---

## 5. Three-Tier Composable Overlay Stack

All overlays live on one ordered **`OverlayStack`** (depth `1..=3`) composed from **three reusable primitives** — never separate per-modal input/scroll engines or giant flattened creation wizards:

1. **Tier 1 — Transient Pointer & Micro-Popovers (`OverlayCard` / `InlineEntry`):**
   - **`Radial`** (marking & sculpt pie)
   - **`InlineEntry`** (`ValueInput` & `InlineRename` — single-line entry backed directly by `ParamSpec::parse` / `EntityName` validation)
   - **`Picker`** (`FilterPicker` compact contextual choice list)
   - **`Confirm`** (target-aware confirmation guard: distinguishes **unsaved Project** save/discard/cancel from **unsaved Take** seal/save/discard/cancel so confirming a Take load never silently saves the wrong artifact)
2. **Tier 2 — Command & Inspection Popovers:**
   - **`Palette`** (`FilterPicker` with title-priority banded fuzzy ranking: `EXACT → PREFIX → WORD_BOUNDARY → SUBSTRING → ALL_TOKENS → SUBSEQUENCE → BADGE → SUBTITLE`, invoked via `` ` `` / `Cmd+K`; shortcut badges derived dynamically from the authoritative keymap)
   - **`SongProperties`** (`PropertySheet` backed by Song `Conductor` `ParamSpec`s: title, key/scale, tempo, meter, harmony, feel, end rule)
   - **`EventInspection` & `Diagnostics`** (`OverlayCard` showing evaluated event provenance or sample/control health)
3. **Tier 3 — Full Studio Sheets (Justified Multi-Field / Auditioning Surfaces Only):**
   - **`FileHub`** (`FilterPicker` + `PropertySheet` tabs for projects, templates, examples, `.rbs` import, portable bundle & WAV/stem export — every destructive project-replacing path routed through `Confirm` when `Document::dirty()`)
   - **`SampleBrowser` / `PresetBrowser` / `GrooveBrowser`** (`FilterPicker` in `SplitPane` mode with pointer action buttons and **revision-guarded `PreviewSession`** guaranteeing zero-trace rollback on `Esc`, refusing rollback if an external edit bumped the document revision)
   - **`Settings`** (`PropertySheet` for Audio/MIDI hardware, Theme, Font Family, UI Scale, and live workspace defaults — zero dead rows for retired chrome)
   - **`Help`** (`OverlayCard` / tabbed searchable guide whose shortcut listings derive directly from the live binding tables)
   - **Focused Capture/Export & Advanced Algebra Sheets:** `Bounce`, `Record`, `SavePreset`, `FreezeNode`, and advanced multi-input `Authoring` (`Euclidean`, `Seed`, `Follow`, `Concat`, `Stack`) composed via small `PropertySheet`s — never used for simple creation, renaming, or reordering.

---

## 6. Live Performance, MIDI & Audio Capture Surfaces

- **Live performance layer:** Universal `Alt` live performance bindings (`Alt+1..0` sections, `Alt+q..p` lanes, `Alt+m/s/x/c` mute/solo/release/keep, `Alt+Enter` stage/fire) operate consistently in Base Modes without preempting text input inside open overlays.
- **Unified `Audition` state machine:** One mutually exclusive controller owns both `ScoreAudition` (solo or live-join node/placement audition) and `VoiceAudition` (Rack pad, sample slice, preset/file preview), guaranteeing consistent `Space` stop, `A` toggle/retrigger, `Esc` cancel, generation-matched telemetry, and post-mute Cue bus routing.
- **Hardware MIDI symmetry:** 1-key `MidiLearn` (`M`), live Note/CC/Macro recording (`R`), soft-pickup takeover, and focused Smart Macro auto-mapping cover **all** automatable `ParamRef` families symmetrically (Rack, Zone, Module, Cable, Out strip, Send, Node, Lane, Placement, Song, Section, Macro).
- **24-bit Audio Recording:** Hardware input monitoring (`Off | Auto | On`), threshold/count-in/quantized capture, and single-transaction commit into a new Voice Rack (`Sampler` → `Out`) + `Notes` Node + Lane + Placement.
