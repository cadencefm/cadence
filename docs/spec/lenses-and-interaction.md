# Lenses, Direct Manipulation & Interaction Contract

Aim for production-grade interaction. Try the complete gesture during playback and improve any step that breaks focus, timing or musical context. See [regression testing and quality assessment](../verification.md#regression-testing-and-quality-assessment).

This specification defines Cadence's workspace model, two-axis **Score / Material Rack / Sound Rack** interaction architecture, pointer and keyboard contracts, composable overlay tiers, and the strict boundary between `cadence-app` (session controller) and `cadence-gui` (GPU renderer and pointer input). Visual styling, elevation, scaling, and widget anatomy live in [Design System](design-system.md).

> **Target design.** See the [user guide](../guide/01-quick-tour.md) for available workflows.
>
> [Architecture](https://github.com/cadencefm/cadence/blob/main/ARCHITECTURE.md) · [Design System](design-system.md) · [Arrangement Space](arrangement-space.md) · [Material & Timing](material-and-timing.md) · [DSP & Audio Engine](dsp-and-audio-engine.md)

---

## 1. Modeless Bimanual Philosophy & Two-Axis Symmetry

Cadence is a **modeless, bimanual direct-manipulation studio** organized around two symmetric Rack axes over the **Score**:

- **Horizontal axis (Time / Sections) → `Material Rack`:** Placements on the Score instance composition graphs driven by Transport / Conductor time. Selecting any placement (or step) opens its upstream node graph in the **Material Rack**, answering *why* those notes exist.
- **Vertical axis (Lanes) → `Sound Rack`:** Lanes target unified Sound Racks (Voice, Bus, Return, Master) driven by compiled musical events and audio streams. Selecting any lane or bus opens its signal graph in the **Sound Rack**, answering *how* it sounds.
- **Two base workspace modes only:**
  1. **`Normal` (Studio):** Permanently live direct-manipulation canvas. Every note, clip, dial, fader, curve handle, cable, send, and stage is immediately interactive via pointer or hover-first verbs — with zero modal Edit or Insert barrier.
  2. **`Jam`:** Live performance QWERTY-instrument and scene-launch layer (`Cmd/Ctrl+J` or `G` Pie), locking live section/lane launching and a 13-key chromatic piano onto the keyboard.
- **Pointer and left hand.** The pointer or touch identifies a musical subject. Keep the other hand near WASD for contextual verbs. Decide the recipient, selection change and focus change separately. A click can establish a continuing edit. A quick Mixer mute, solo, insert bypass or view fit leaves the editing context intact.
- **Hover-first, selection-second.** Left-hand contextual verbs (`Q` Pie, `R` Rename, `D` Duplicate, `X` Delete, `W` Mute/Bypass, `S` Solo, `A` Audition, `M` MIDI Learn, `0` Reset, `E` Exact Value) prefer the **hovered entity**. Explicit lens navigation suppresses a parked pointer until motion. Without an active pointer target, use the focused selection. A Mixer row belongs to its strip. `W` bypasses an insert and mutes the strip from any other row. `S` solos the strip from every row. A Sound Rack follows the same rule in every tab. A module, zone, insert or modulator answers for itself, and the rack answers what its part cannot. An insert or modulator opened in the chain is the selection until it closes. `X` never passes to the rack. In the Material Rack, a stage, side input or Patchbay node stands for that whole phrase or stage, so a key over it never edits the notes of the open one. A phrase has no bypass, so `W` there mutes the rack that plays it. In the Bank, a phrase, a launch slot and a section each answer for themselves. Pointing at an item and selecting it give the same result. Empty Mixer chrome and retired hits consume both keys without changing the sound. `Q` and right-click are one gesture. Both focus the lens, select the object under the pointer and open its menu. A phrase edit follows the Edit scope of the focused Material Rack. An edit made from any other lens changes the shared source. `F` fits the addressed Mixer tile. The header projects available actions from the same target and bindings. The Output monitor owns no mute or solo target. It consumes these keys without changing sound, selection or focus when pointed at, or when focused with no other lens under the pointer.
- **Zero-modal creation:** Everyday musical sketching never opens multi-pane form wizards. Creation happens directly on the Score or Rack and commits in a single undoable transaction.

---

## 2. BSP Tiled Workspace & Self-Contained Lenses

The workspace is a **binary space partition (BSP) tiling tree** of dockable, resizable, zoomable and pinnable lenses. The [studio header and footer](design-system.md) keep their geometry as focus changes.

**Direct lens shortcuts in Studio**

| `1` | `2` | `3` | `4` | `5` |
|---|---|---|---|---|
| Score | Material Rack | Sound Rack | Mixer | Sample |

These are single keystrokes with no menu prefix. Each command focuses or opens the corresponding lens independently of the preset commands. Jam, Phrase Bloom and active overlays consume their own inputs before the studio bindings.

A lens command has one destination across direct keys, the Go radial, the Action Palette and pointer controls. When navigation changes the focused lens, its commands own the keyboard until the pointer moves or clicks again. A stationary pointer over a reused tile must not redirect `Q`, `V` or a single-key edit to its former subject. An empty Sample lens can monitor recording and has no MIDI Learn target until it addresses a sampler. Orbit opens on the selected visit. Opening Output twice keeps the monitor visible. The visibility toggle can hide it.

Ask the command owner for the label of an action. Display only a shortcut that would invoke it in the indicated context. For example, when Phrase Bloom takes a number key for entry, the palette must omit that direct lens shortcut. Help identifies the mode each row describes.

**Workspace layouts** are separate commands. The Layout radial opens with `Z`. Choose **Layout Presets** with `D`, then a number. The corresponding Action Palette command applies the same preset. Keep the preset selector out of the header.

| Key sequence | Action Palette | Lenses |
|---|---|---|
| `Z` → `D` → `1` | `Layout: Compose` | Score and Material Rack |
| `Z` → `D` → `2` | `Layout: Sound Design` | Material Rack and Sound Rack, with Bank as the placeholder until a Voice Rack exists |
| `Z` → `D` → `3` | `Layout: Mix` | Score and Mixer |
| `Z` → `D` → `4` | `Layout: Song Map` | Composition or Signal Graph, Score and Material Rack |

- **Global navigation.** The header’s device name opens **Devices → Audio**. `+ Tile` adds a tile, `Follow` controls playhead tracking and `?` opens Help. The footer keeps navigation breadcrumbs clickable while the status changes. Its **Palette** button opens the Action Palette.
- **Tile actions.** Split, drag to a docking target (left, right, top, bottom or swap), resize shared edges, maximize, pin or close a tile. Click the body to focus a tile. Double-click its header to maximize or restore it. `Tab` and `Shift+Tab` cycle through every tile, including Output. A monitor observes the signal and still participates in all workspace gestures. Opening Output from Settings or the Go radial adds a pinned monitor without stealing focus. Closing a tile targets its identity. The global monitor switch applies to every Output tile and respects the tile limit and last-tile guard.
- **`Follow` vs. `Pin` govern inspection; `Edit scope` governs authorship:**
  - **`Follow` (default):** Automatically retargets to the active `(visit/occurrence, lane, material/sound, step)` context selected in sibling Lenses (e.g., selecting Build II's Arp 32nd Lift on the Score updates a following Material Rack and Sound Rack; clicking `Pad Chords` highlights all consuming placements on the Score).
  - **`Pin`:** Locks a Lens to its current occurrence/entity so you can compare visits (e.g., pin Build II in Material Rack while clicking Build I in Score) or edit side by side.
  - **Edit scope** determines which authored object changes. **Source** edits the shared definition. **Section** applies to its visits unless a visit has a more specific override. **Visit** affects this occurrence, including any branches using the changed stage within it. **Local** writes only step exceptions on an authored placement. A shared placement can recur. Selecting Local must never let a bypass, side input or properties edit mutate shared material.
- **Self-contained Lens state:** Each open tile owns its own typed viewport, scroll offset, zoom factors, active tab (`Panel | Patchbay | Zones`), edit scope, and local selection. Focusing a different tile never unpacks state into global controller fields.
- **Uniform `FocusContext` / `HoverContext`:** Every Lens reports `(visit, lane, entity: Option<EntityRef>, param: Option<ParamRef>, step, musical_scope)` so cross-highlighting, global verbs, MIDI Learn, audition, and status-bar hover echo compose uniformly.

### 2.1 Primary Lenses (5)

| Lens | Role | Key Capabilities |
| :--- | :--- | :--- |
| **Score** | Song timeline (*where & when*) | Multi-sheet placements (`Song`, `§ Section`, `‡ Instance`, `Live`), hatched explicit `Silence` spans, collapsible `§ Form` rail, lane headers with `[M]`/`[S]`/`+ Lane`, `Compare` overlay (selected transform's input vs. output directly on the Score), inline **`Placement` bar** (`Start`, `Length`, `Slip`, `Pitch`, `Silence`, `This visit`/`Shared section`, `Replace…`), double-click create-and-place, marquee selection, drag move/resize/duplicate. |
| **Material Rack** | Composition graph (*why these notes exist*) | Projection gathered upstream from any `Node` output over the flat shared `Node` DAG (`Project.nodes`), with **Transport + Section / Visit context as input** and **computed `Placement Out` as output**. Shares unified **`Panel \| Patchbay`** grammar: top clickable horizontal stage strip (with live sparklines, `Bypass`, `+ Stage` from the 18 `TransformOp`s, `Side Inputs` pills wired via type-filtered named/shared nodes), full-width focused stage editor (Piano Roll + opt-in `Phrase Bloom` for `Notes`; Step Grid for `Rhythm`; Curve Editor for `Values`; Parameters + side-by-side `INPUT → OUTPUT` visual diff + audition for Transforms), collapsible **`Trace step`** provenance ribbon, **`Uses N`** consumer cross-highlighting, explicit **`Edit scope`** (`Source` / `Section` / `Visit` / `Local`), and **Lens-level pinned live stage monitors** (pure UI state with zero `Node` pin schema: **`Placement Out`** pinned by default as a compact live strip, with optional pinning of 1–2 intermediate stages or context strips so upstream edits show their live downstream consequence without sacrificing editor space). |
| **Sound Rack** | Signal graph (*how it sounds*) | Unified Voice, Bus, Return, or Master Rack. Shares **`Panel \| Patchbay`** (+ **`Zones`** key/vel/choke map on Voice Racks): **`Panel`** has a clickable top chip strip starting with **`[PINS Quick]`** (the curated Macro Circuit showing pinned modules with live 2D plots and amber-dotted pinned controls grouped on each module card) followed by every individual module chip (clicking a module chip or card header opens its full-width module editor directly below the strip, matching Material Rack's Panel); **`Patchbay`** uses the exact same typed-port node-and-wire canvas (including `z-1` feedback), terminating in the Rack's **`Out`** strip. |
| **Mixer** | Console view of all Sound Racks | Horizontal side-by-side projection of every Sound Rack's terminal **`Out`** strip (faders with `+6 dB` headroom, pan, pre/post meters, `[M]`/`[S]`, sends, quick processor/FX slot chips, and selective routing wires drawn for the selected/hovered strip). |
| **Map** (`Composition Graph` / `Signal Graph`) | Project-wide zoom-out graph | Interactive multi-column graph toggling between **Composition Graph** (shared sources, inline/expanded transform chains, branches, and target Voice Racks with `Open rack ↗`) and **Signal Graph** (Rack audio, send, duck, and modulation routing). |

### 2.2 Focused Utility Lenses
- **Orbit:** Compare [musical phase](#orbit-and-musical-phase) across selected parts and source stages while retaining the inspected Score position.
- **Sample:** Cached multi-resolution peak/RMS waveform for any `Sampler` module, draggable crop/loop/slice handles, transient/grid slicing, slice-to-kit, live audio input monitor, and undoable offline WAV edits (`Trim`, `Normalize`, `Reverse`, `Fade In`, `Fade Out`).
- **Macros:** Song Macros `M1..M8` hero rotary dials with binding lists, inverted-range bars, and drag-to-bind wire authoring.
- **Launchpad (Bank):** Live quantized lane clip launching, Section switcher, Staging (`S`), and `Keep` into Song/Instance sheets.
- **Take:** Armed `.take.jsonl` performance bar timeline, visual range selection, bar-range `Keep`, and guarded `Discard`. A write failure shows **Save failed** and a **Save Take…** action that opens File Hub at the take destination. Cancelling that sheet keeps the performance available.
- **Devices:** Hardware `Audio | MIDI` interface, sample rate, buffer size, input monitoring, MIDI port routing, controller profile, pad monitor, and MIDI mapping table. In Studio, `M` toggles MIDI Learn on a hovered automatable control or the focused mapping target. An armed Learn accepts the next CC, note-on or pitch bend. `Esc` cancels and `X` unlearns. **Toggle MIDI Note + CC Recording** in the Action Palette arms or disarms MIDI capture independently of hardware audio recording and take arming. In Devices, `R` rescans ports.
- **Output:** Master stereo oscilloscope, pre/post Master meters, phase correlation, peak hold, and clip clear.

---

## 3. Direct Manipulation, Pointer Contract & Zero-Modal Creation

### 3.1 `FrameView` + `HitMap` → `PointerOp` Boundary
- `cadence-gui` renders each frame strictly from immutable `(&FrameView, &Theme)` and co-emits typed `HitTarget` geometry into `HitMap` (exact clip-respecting, layer-ordered hit testing).
- Pointer click, double-click, hover, wheel/trackpad scroll, pinch-zoom, and drag sessions live in modular per-domain pointer handlers inside `cadence-gui` that read **strictly from `FrameView` + `HitMap`** without inspecting controller or document internals.
- Every state change crosses into `cadence-app` via typed **`PointerOp`** / command entry points, bracketed by explicit drag-session begin/end calls so continuous drags (knob turn, fader slide, note move/resize, breakpoint sculpt, cable amount) coalesce into **one atomic undo step** (or one live-value ride when driven by automation).
- **Single constant table:** Drag sensitivities, deadzones, slop radii, zoom step factors, and stepped-control increments live in one authoritative table (scaled by `ui_scale` for screen-space distances). Domain limits (velocity floor, note gate bounds, tempo/MIDI ranges) come directly from `cadence-core` constants.

#### Score selection

Each Score tile keeps its own lane, visit, cursor, folded groups, marquee and scroll position. Focus changes, docking and Back preserve these together. A range starts on a lane identity, so folding a group cannot silently move its anchor to another lane.

A marquee selects the authored placement at the first selected visit of that placement. A silence can divide a phrase into several visible segments. Selecting the resumed segment copies the whole phrase once, at the selected visit, including its original timing. An explicit Silence is independently selectable. An uncovered gap has no authored identity. If a gesture loses its tile or its subject, cancel it without redirecting it to a sibling.

The Score lane and placement bars and the Material Rack of a placed phrase offer a Sound Rack link. Show the destination name when space allows. Use the same destination as the direct Sound Rack key. A pinned Material Rack and the Score can name different instruments even when both read the same source. Back restores the source lens, occurrence and cursor, clearing the outgoing navigation message.

Opening Material Rack from a Score placement restores the clicked song step, visit and local phase even when the rack was closed. Following a contributing stage uses its own local clock at that step. When several contributions reach the same stage, prefer the earliest active reading. An explicit trace row selects its particular reading. A pinned Material Rack retains its lane and visit while Score moves. If a pad and an arp share a chord source, opening Sound Rack or Mixer from the arp’s upstream chord editor reveals the arp instrument. The pad remains selected in its own Score tile.

In the Notes editor, sibling ghosts use the playback clocks of the inspected placement and visit. Each active path through a merge contributes its current source pass. Coincident readings draw once. Preserve fractional onsets, scale gate lengths and end each ghost at a clock jump or pass boundary. A simultaneous placement reading the same source cannot change these coordinates. A live Shift ride moves the source clock and its ghosts together.

A patch cable can connect only inside the originating voice and tile. Draw magnetic feedback against the same compatible visible ports used for release. A resize uses current geometry. A replacement patch or closed source cancels the gesture. The Material and Sound Patchbays and the Map retain independent pan and zoom per tile. A musical activity indicator distinguishes a sampled rest from an unobserved branch.

#### Pausing and silence

`Space` pauses where the song is and ends the recordings it started. So does anything else that takes the song from its place: reaching an end that stops, or playing from somewhere new. A loop or a jump to another section ends only the recordings that last longer than the passage it leaves, so a hit just before either one rings through. Notes played by hand don’t depend on the transport, so they sound on. `Shift+Space` is the stronger pause: it also ends every other source, however it was started. Neither cuts a tail, and `Space` resumes from the same step. When the song is already paused, `Shift+Space` ends the sources and never starts playback. It does the same with any panel open, unless you’re typing in it.

#### Playing from the pointer

`Middle-Click` plays the song from the spot under the pointer and selects what is there. Along the Score that is the exact step, whether a placement, a section or nothing is drawn on it. A take’s card plays the song bar it names. A section card or an Orbit part plays from where it starts. A spot that shows no part of the song, such as a lane’s name or a knob, does nothing. On editable `Notes` the click opens Phrase Bloom instead, and a middle-drag pans.

#### Binding and release

A click on a graph, rack or sample captures its tile and subject at press. Score and note drags keep the original time axis. A full step of horizontal movement can start a drag even at subpixel step widths. If the canvas is resized during the drag, end the gesture and retain one undo step for the edits already accepted. Cancel an indexed action if the displayed topology or row identity changes. A sample scrub follows its original zone, sampler and decoded audio through the drag. Replacing the audio with another buffer of equal length ends the gesture.

Crop brackets, loop handles and slice labels occupy separate vertical positions even at a shared frame. Show both crop handles at the full extent before trimming. A slice index addresses the authored cue even if the crop hides earlier cues. A playback region without a cue has no rename or delete target. Entering an exact sample cursor position changes only the view.

Opening a context menu on a switch can inspect the associated object without operating the switch. A primary click toggles once. Two quick primary clicks return to the original setting. A zone menu preserves the pad grid. A direct selection of a zone pill enters its circuit.

Section **Append Pass** places a fresh shared visit after the last visit in the form. The Score and the section radial invoke the same operation. Material choices use the selected type, occurrence and remaining period budget. Only launch slots and section-owned placements can select the section clock.

A sheet click belongs to one open sheet and one mapping of rows to items. A filter change, a reorder or a replacement sheet cancels pending activation even when labels and row counts match. Previewing the selected item may keep a valid double-click alive. A Load button acts only on the selection it displayed. Opening another workflow from the keyboard starts a new click sequence.

The initiating chip, module or Macro handle owns the source identity. The destination comes from the release coordinates in the current frame. A hover highlight is a preview. Dropping over a blank area, a covering overlay or an incompatible control has no musical effect. A successful drop is one undoable change.

| Source | Destination | Authored change |
| --- | --- | --- |
| Normalized Values | An automatable control without an existing curve | Direct modulation retaining the source node |
| Macro handle | An automatable non-Macro target | Macro binding |
| Rack LFO or envelope | Output, send or effect on the same rack | Rack modulation link |
| Voice LFO or envelope | A knob corresponding to a physical CV input in the same zone | Patch cable to that input |

#### Material insertion and trace

A placement references a playable Material output. The editor distinguishes its authored binding, the reusable graph producing it, and the stream evaluated for a given use. A layout change keeps the inspected stage, downstream output, visit, and edit scope together whenever the same Material Rack is present in both layouts. A selected stage in the rack does not become the output just because the musician opened its editor. The transport reports one consistent playhead position and section. The trace reports the inspected song position and the corresponding local step for each stage.

`+ Stage` processes the current output. In Source scope it redirects shared consumers and keeps existing parameter identities on the upstream input. Section and Visit scopes use the effective material in that context. The first scoped edit preserves the parameter pins, Macro bindings and curves that already affect its input. Creation, connection and scope change belong to the same transaction. A standalone branch opens as a new source with no inherited placement cursor.

For a long placement following the conductor, compute uses at each section boundary. Keep the placement intact and highlight just the affected time ranges. Trace the sounding inputs at their actual clocks, including held chord onsets and fractional samples on per-note controls. Explicit Silence has no output events and retains inspection of the obscured material.

#### Trying a change in the mix

**Audition** plays a definition or sound on its own terms. **Compare** shows what a stage does to its input. **Original / Trial** lets the musician hear a proposed edit in the surrounding song. These answer different questions and have separate commands.

1. Start from a placement or a stage held at an occurrence. An unanchored definition with several uses offers a choice of occurrence. Preserve the initiating lens, output, visit, phase, pickup, section context, downstream stages and destination.
2. Preview the change at that occurrence. Switch between Original and Trial on the same transport, with the same deterministic choices for unaffected material. Other lanes feeding the same rack continue to play. A mask or Silence can still suppress the edited event. Trace explains the result.
3. Show which uses would inherit each valid scope. **Local** changes placement steps and can recur on a shared placement. **Visit** can reach several readers in one visit. **Section** reaches the section's visits. **Source** changes the shared definition wherever it is inherited. A branch edit requires an explicit choice of connection. Recompute and let the musician hear the intended scope before Keep.
4. **Keep** accepts one edit. **Cancel** returns to the original mix without moving the playhead or changing another lens. A stale trial cannot overwrite a later edit. While recording, distinguish the sound of a trial from what the take can replay before allowing a switch.

For example, change an arp voicing in the second Build, compare both Builds and inspect the pad that reads the same chord. Changing the shared chord for this visit can alter the pad too. Show that consequence and offer the arp branch when the intent is to change only the arp.

#### Following a relationship

Inspection is a read operation. Show the immediate neighbors of the selected object with named ports and direction. Following a row, opening the full Patchbay and changing a binding are distinct actions. Give keyboard focus and pointer selection the same destinations. Back restores the previous subject, visit, step, selection and viewport.

| Starting point | What the musician can inspect and follow |
| --- | --- |
| Note, rest or ghost | Source lane and stage, placement, local exception, mask or Silence. Offer a choice when several readers contribute. |
| Material stage | Main and side inputs in port order, aligned to the inspected song interval, and the downstream outputs that use them. |
| Sound module | Audio sums, CV sources and amounts, and destinations. Identify paths through hidden modules and stop at feedback edges. |
| Mixer strip | Main output, sends, incoming sources and sidechains, including offscreen destinations. |
| Driven parameter | Written and effective values, active driver and shadowed bindings. Identify the owning chain even when labels match. |

#### Orbit and musical phase

Choose a reference such as bar, section or source cycle. A ring can follow a played part or hold a contributing stage in its placement context. Label the source period, phase and offset separately from the evaluated interval. Show the next alignment and any intervening restart, exit or loop boundary. A display limit can shorten a preview but cannot redefine a period. A phase edit identifies the affected use and leaves the source intact.

For a 14-step motif in 16-step bars, the motif and bar starts coincide after 112 steps, at bar eight if both start on the first downbeat. A 128-step harmony brings the combined period to 896 steps. If the song restarts after 128 steps, distinguish that restart from the theoretical full cycle. Select, filter and pin rings independently of lane order. Indicate hidden parts and retain Score position when following a ring.

#### What a verb acts on

Select **Bass** in the lane gutter and press `Q`. The menu is titled with that lane. Every direct key now means the same lane: `R` renames it, `W` mutes it, `S` solos it. The answer comes from the addressed lens, so a composer working from the keyboard and a player pointing at a strip can both predict it.

1. An eligible object under the pointer comes first.
2. Otherwise use the lens's selection. The Score's bottom bar shows it: the placement, lane or section last chosen. Moving the cursor returns to the placement under it, or to the lane when nothing plays there.
3. A multiple selection takes `D` and `X` as a group.

`X` removes the addressed item. `Shift+X` removes a container: the addressed object when it is a lane, section or rack, otherwise the object that owns it. A placement written in a section belongs to that section, one written in a single visit belongs to that visit, and one on the song belongs to its lane. An insert, module or zone belongs to its rack in every lens. A phrase or transform has no single owner, so `Shift+X` removes it everywhere it is used. Removing a container asks first and names it.

Mute and solo belong to a part, so `W` and `S` on a placement act on its lane. On a phrase or an insert they act on the rack that plays it, except that `W` bypasses an insert or a transform itself. A verb that does not apply says so and changes nothing. It never moves on to a neighbor. `W` and `S` never move your selection. A placement or section stays selected while you mute or solo any lane. A placement is titled with the phrase it plays, so `R` on a placement renames that phrase and shows how many uses share the name.

### 3.2 Trackpad, Scroll & Zoom Ergonomics
- **Mixer, Bank and Macros.** The hovered tile owns both zoom axes. Horizontal zoom changes strip or card density. Vertical zoom changes the space for mixer chips, Bank rows or Macro bindings. The chosen text scale remains stable. Reset affects only the addressed tile. A pinned Mixer keeps its selected rack while following siblings track the shared subject. A Bank filter stays with its tile.
- **Scroll scrolls viewports — never jumps selection cursors.** Wheel and two-finger trackpad deltas scroll the hovered scrollable pane directly (including Patchbay/Map panning when tiled at half width), with axis-lock deadzones preventing diagonal bleed between horizontal strip scrolling and vertical parameter scrolling.
- **Using a graph leaves it where it is.** A click, or a key pressed over a card, cable or module, never moves the picture, so the next click or key reaches the same thing. This holds in the Signal Graph, the Composition Graph and every Patchbay, and when the click also gives the tile focus. Zooming, `F` and choosing something in another lens bring the selection into view.
- **Editing notes leaves the rows where they are.** In a Notes lens nothing done with the pointer refits or recenters the pitches, so the note stays under the hand. That covers clicks, new notes, drags, the step ruler and keys pointed at a note. Dragging past the top or bottom scrolls the lens to keep the note in view, one row for each row of travel and at the same row height. Dragging back brings the same rows back. Choosing a note without pointing at it, from a controller or with undo, brings it into view.
- **Zoom anchors cleanly under the pointer:** Horizontal and vertical zoom (`Cmd/Ctrl + Wheel`, trackpad pinch, or zoom chords) anchor around the hovered time/pitch coordinate; `F` fits the active viewport cleanly.
- **Material time axis.** At 100% the span is one bar in the inspected meter, with a minimum of 16 steps when available. Horizontal zoom ranges from one step through the entire authored source or placement. Combined periods can exceed a song, so a single window spans at most `MAX_SONG_STEPS`. `F` toggles between fit and 100% at any starting scale. Wheel and pinch preserve the time under the pointer to the nearest step within the available range. Active Follow retains the playhead. Keep ruler labels legible at every scale, preserve authored breakpoints and Hold transitions, and resolve overlapping point handles by proximity within the same canvas. Drawing size and the logical time occupied by an event are independent.
- **Fine precision & reset:** Holding `Shift` during any continuous drag engages `0.1×` fine precision; `Alt+Click` (or `0` on hover) resets any parameter to its `ParamSpec` default or releases a live value.

### 3.3 Zero-Modal Creation & Direct Quantization

| Musical Intent | Direct Primary Gesture | Secondary / Power Path |
| :--- | :--- | :--- |
| **Create & place Material** | **Double-click** empty Score lane → creates bar/section-length `Notes` node, places it there, and opens it in Material Rack (1 atomic undo). | `Q` / `Right-Click` empty lane → `New Material Here` / `Place Existing…` |
| **Add Lane + Voice Sound Rack** | Click **`+ Lane`** in the Score lane gutter → creates a ready-to-play Lane + default Voice Sound Rack in 1 click. | Preset Browser / Action Palette |
| **Insert / Fork Material stage** | Click **`+ Stage`** (insert transform/variation in chain) or **`Fork`** (fork independent branch) in Material Rack header. | `Q` Material Pie / Patchbay wiring |
| **Paint & resize Note** | **Click-drag** empty Piano Roll paints a step-quantized note; **dragging the right-edge gate dot** snaps gate to grid increments (`0.25` / `0.5` / `1.0` step); hold `Alt` (or `Shift` `0.1×` fine) for free continuous gate. | `Q` Note Pie → `Gate` sculpt / `=` exact |
| **Resize selected notes** | Dragging a selected gate edge or velocity stem applies one common delta to the selected voices. Clamp that delta to the intersection of all allowed ranges. Keep the selection and commit the gesture as one undo entry. | An unselected handle edits its own voice. |
| **Quantize Notes** | **`Q` / `Right-Click`** in `Notes` editor → **`Quantize`** (`Snap Start`, `Snap Gate`, `Quantize Both`) on hovered note, marquee selection, or whole stage. | Action Palette `Quantize` |
| **Rename any entity** | Press **`R`** (or radial `Rename`) on the pointed or selected object → single-line `InlineRename` popover with select-all highlight (`Enter` commits, `Esc` cancels). See [what a verb acts on](#what-a-verb-acts-on). | — |
| **Patch / Bind Control** | Drag from any output port to an input port in `Patchbay`, or cross-tile from a Macro, `Values` material, or Sound Rack `LFO`/`Env` onto any target dial/fader → atomic link/cable commit. | `Q` / `Right-Click` any control → `Bind` sub-ring |

---

## 4. Dwell-Free Capsule Radials & Phrase Bloom

### 4.1 Dwell-Free Marking & Sculpt Radial
Invoked via **`Right-Click` / `Right-Hold`** or ergonomic left-hand keys (**`Q`** contextual entity/control pie, **`G`** Go/Lens pie, **`T`** Transport/Capture pie, **`V`** View/Zoom pie, **`Z`** Layout pie):

- **Hold-aim-release (marking menu):** Holding the trigger aims sectors with zero dwell delay and fires the aimed action on release; retreating inside the scaled center deadzone cancels cleanly without mutating state.
- **Quick tap parks open:** A brief tap parks the radial open for deliberate clicking, scrolling, or sub-ring navigation (with a clickable center `[←]` Back button on sub-rings).
- **Deliberate Sculpt petals:** Dragging *across* a parameter petal never auto-mutates or locks it; adjusting a Sculpt petal requires deliberate `Left-Drag` (or `=` for inline exact entry right in the radial Crown, `Alt+Click` to reset, `Right-Click` to open its `Bind` sub-ring).
- **Unified `ParamSpec` & `EntityRef` dispatch:** Radial builders query entity/parameter metadata directly instead of duplicating formatting, clamping, or action wiring.

### 4.2 Opt-In `Phrase Bloom` Continuation Halo
Toggled via the `Notes` stage toolbar **`[Bloom]`** pill or `Middle-Click` on editable `Notes` stages. Maps musical continuations onto the stationary left-hand cluster (`W E R T` ascending intervals, `S D F G` descending intervals, `A` repeat, `X` rest, `1..4` durations, `.` dotted, `Z` voicing cycle) for fast one-handed melodic sketching without entering a separate modal state.

---

## 5. Three-Tier Composable Overlay Stack

All overlays live on one ordered **`OverlayStack`** (depth `1..=3`) composed from **three reusable primitives** — never separate per-modal input/scroll engines or giant flattened creation wizards:

1. **Tier 1 — Transient Pointer & Micro-Popovers (`OverlayCard` / `InlineEntry`):**
   - **`Radial`** (marking & sculpt pie)
   - **`InlineEntry`** (`ValueInput` & `InlineRename` — single-line entry backed directly by `ParamSpec::parse` / `EntityName` validation)
   - **`Picker`** (`FilterPicker` compact contextual choice list, including `Replace…` material/stage picker and `Uses` consumer jump list)
   - **`Confirm`** (target-aware confirmation guard: distinguishes **unsaved Project** save/discard/cancel from **unsaved Take** seal/save/discard/cancel. When a save finds **another file with its name**, it offers keep both, replace or go back, and `Enter` keeps both)
2. **Tier 2 — Command & Inspection Popovers:**
   - **`Palette`** (`FilterPicker` with title-priority banded fuzzy ranking: `EXACT → PREFIX → WORD_BOUNDARY → SUBSTRING → ALL_TOKENS → SUBSEQUENCE → BADGE → SUBTITLE`, invoked via `` ` `` / `Cmd+K`; shortcut badges derived dynamically from the authoritative keymap)
   - **`SongProperties`** (`PropertySheet` backed by Song `Conductor` `ParamSpec`s: title, key/scale, tempo, meter, harmony, feel, end rule)
   - **`Diagnostics`** (`OverlayCard` showing sample readiness and `ControlWarning` health)
3. **Tier 3 — Full Studio Sheets (Justified Multi-Field / Auditioning Surfaces Only):**
   - **`FileHub`** (`FilterPicker` + `PropertySheet` tabs for projects, templates, examples, `.rbs` import, portable bundle & WAV/stem export — every destructive project-replacing path routed through `Confirm` when `Document::dirty()`)
   - **`SampleBrowser` / `PresetBrowser` / `GrooveBrowser`** (`FilterPicker` in `SplitPane` mode with pointer action buttons and **revision-guarded `PreviewSession`** guaranteeing zero-trace rollback on `Esc`, refusing rollback if an external edit bumped the document revision)
   - **`Settings`** (`PropertySheet` for Audio/MIDI hardware, Theme, Font Family, UI Scale, and live workspace defaults — zero dead rows for retired chrome)
   - **`Help`** (`OverlayCard` / tabbed searchable guide whose shortcut listings derive directly from the live binding tables)
   - **Focused Capture/Export & Advanced Algebra Sheets:** `Bounce`, `Record`, `SavePreset`, `FreezeNode`, and advanced multi-input `Authoring` (`Euclidean`, `Seed`, `Concat`, `Stack`) composed via small `PropertySheet`s — never used for simple creation, renaming, or reordering.

---

## 6. Live Performance, MIDI & Audio Capture Surfaces

**Review and keep.** Let the musician choose lanes and time ranges, audition the recorded passage and compare it with [what Keep will write](material-and-timing.md#keeping-a-performance). Show where notes, launches and rides will land and which events cannot be represented. Preserve the take for another pass.

**Retrospective MIDI.** For enabled inputs, Capture retains a bounded recent history of notes and controls with their original timing and destinations. Expose the available interval and any input gaps. Review is read-only until the musician chooses what to retain. Changing projects retires the history. This buffer is independent of microphone recording, MIDI overdub and take arming.

- **Live performance layer:** Universal `Alt` live performance bindings (`Alt+1..0` sections, `Alt+q..p` lanes, `Alt+m/s/x/c` mute/solo/release/keep, `Alt+Enter` stage/fire) operate consistently in Base Modes without preempting text input inside open overlays.
- **Unified `Audition` state machine:** One mutually exclusive controller owns both `ScoreAudition` (solo or live-join material/stage/placement audition) and `VoiceAudition` (Sound Rack pad, sample slice, preset/file preview), guaranteeing consistent `Space` stop, `A` toggle/retrigger, `Esc` cancel, generation-matched telemetry, and post-mute Cue bus routing.
- **MIDI port lifecycle.** Devices, the header and feedback show the actual connections. Keep input and output independent. Refresh inventory in the background and on rescan. A failed scan preserves the last complete inventory. Losing the input releases held hardware notes and clears pickup and CC state. Reconnect a missing direction only when its exact name is unique. An explicit Off stays off during refresh. Republish display, transport and pad state when the controller returns.
- **MIDI event gaps.** Release held hardware destinations before processing the next retained input. Clear pending pickup and CC gestures. Preserve unrelated Jam-key holds. Keep an incomplete-recording warning visible across later incoming events.
- **Hardware MIDI symmetry:** 1-key `MidiLearn` (`M`), live Note/CC/Macro recording (**Toggle MIDI Note + CC Recording**), soft-pickup takeover, and focused Smart Macro auto-mapping cover **all** automatable `ParamRef` families symmetrically (Sound Rack, Zone, Module, Cable, Out strip, Send, Material Node, Lane, Placement, Song, Section, Macro).
- **24-bit Audio Recording:** Hardware input monitoring (`Off | Auto | On`), threshold/count-in/quantized capture, and single-transaction commit into a new Voice Sound Rack (`Sampler` → `Out`) + `Notes` Node + Lane + Placement.
