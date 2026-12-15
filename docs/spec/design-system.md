# Cadence Design System

Canonical visual language, theme token contract, typography and scaling rules, chrome budget, and core widget anatomy for `cadence-gui`. Every Lens, chrome bar, widget, overlay, and theme token must conform to this specification.

> **Target design.** See the [user guide](../guide/01-quick-tour.md) for available workflows.
>
> [Architecture](https://github.com/cadencefm/cadence/blob/main/ARCHITECTURE.md) · [Lenses & Interaction](lenses-and-interaction.md) · [Arrangement Space](arrangement-space.md) · [DSP & Audio Engine](dsp-and-audio-engine.md)

---

## 1. Visual Philosophy, Elevation & Theme Token Contract

Cadence is a precision musical instrument: calm architectural structure supporting high-clarity live musical signal.

### 1.1 Quiet Structure, Loud Signal
- **Structure stays neutral.** Tile frames, inactive tabs, resting module cards, tree cards, resting pills, and split gutters use muted neutral hairline borders (`border.hairline` / `border.subtle`).
- **Color is reserved for musical meaning and active state:**
  1. **Active focus, hover, or drag:** Only the focused tile border, active tab, aimed radial petal, or hovered/dragged control illuminates with an accent rim or surface lift.
  2. **Musical signal & data:** Notes, clips, waveforms, filter curves, envelope shapes, meters, playhead, and active modulation arcs carry semantic color.
  3. **Health & destructive states:** Clipping, audio overload, missing assets, and destructive actions.
- **No competing outlines:** Never wrap all inactive tabs, resting cards, or resting items in full-saturation colored borders simultaneously. Identify resting cards with a `2px`–`3px` edge accent bar, colored dot, or tinted value readout while keeping the outer border neutral.

Hover and selection use the same visible control bounds and corner radius. A selected mixer fader or pan control receives a tint on hover and keeps a single outline. Its pointer target can extend beyond that outline for easier grabs. The fader travel used for mapping values remains independent of this padding.

### 1.2 Five-Level Elevation Ramp
All colors derive strictly from `&Theme`, preserving WCAG contrast and visual hierarchy across dark (`CadenceDark`, `MidnightNeon`) and light (`StudioLight`) polarities:

| Level | Surface Role | Usage |
| :--- | :--- | :--- |
| **L0 — Recessed Well** | `surface.recessed` | Workspace gutter backdrop, 2D plot wells, piano-roll grid canvas |
| **L1 — Tile Surface** | `surface.canvas` | Tile body container, docked rails (`MATERIAL`, `§ FORM`) |
| **L2 — Elevated Card / Header** | `surface.header` / `surface.elevated` | Global bars, tile headers, resting module cards, tree cards |
| **L3 — Interactive Control** | `pill_colors` / dial caps | Resting pills, knob caps, clip bodies |
| **L4 — Floating Overlay** | `glass` + `overlay_scrim` | Radial menus, compact popovers, Action Palette, File Hub, library browsers, Help |

Each level is lighter than the one beneath it in every theme. Every ink reads at `4.5:1` or more against each surface and fill it is set on, including `border.hatch`, which hatches what nothing sounds in (an explicit `Silence`, the time past the song's end) and stays quiet enough for muted text over it.

### 1.3 Complete `&Theme` Token Discipline
`crates/gui/src/theme.rs` is the sole owner of color, contrast, typography, spacing, stroke, radius, and glow tokens. Widgets and Lenses never synthesize visual tokens ad hoc:

- **Zero hardcoded RGBA / hex outside `theme.rs`:** Color construction is private to `theme.rs`; WGSL shaders and widgets receive only linear colors resolved from `&Theme`.
- **Polarity-aware blending:** Opacity lifts, dimming, scrims, and hardware LED/pad fills adapt through `&Theme` methods aware of dark vs. light polarity (`StudioLight` never receives raw dark-mode alphas or unadapted hardware LED fills). Active pills and tabs always use the contrast-checked foreground returned by `theme.pill_colors(...)` rather than painting raw accent text over tinted backgrounds.
- **Complete token surface on `&Theme`:**
  - **Typography (`font: FontTokens`):** 6-step scaled ramp (`title`, `body`, `small`, `caption`, `micro`, `nano`). **Arithmetic on font sizes (e.g. `theme.font.small - 1.5`) is forbidden** — choose the semantic step directly.
  - **Spacing (`space: SpaceTokens`):** Scaled spacing rhythm (`xs`, `sm`, `md`, `lg`, `gap`, `row_h`, `pill_h`) derived from `UiMetrics` rather than inventing freehand pixel gaps per file.
  - **Radii, Stroke & Glow (`radii`, `stroke`, `glow`):** Named border widths (`hairline`, `focus`, `accent`), corner radii (`panel`, `card`, `badge`, `pill`), and glow intensities (`none`, `subtle`, `active`) replace arbitrary inline floats.

---

## 2. Typography, `Slug` GPU Vector Text & Global UI Scaling

### 2.1 100% Textureless `Slug` GPU Vector Pipeline
- `skrifa` is used **exclusively** for OpenType table parsing, em-normalized metric extraction (`FontMetrics`), and quadratic Bézier outline extraction (`crates/gui/src/font.rs`).
- **100% of on-screen text and vector icons render through the textureless `Slug` WGSL GPU vector shader** (`crates/gui/src/gpu/slug.wgsl`). Zero bitmap font atlases or CPU glyph rasterization fallbacks are permitted.
- Embedded dual-monospace families (`Intel One Mono`, `JetBrains Mono`) provide natural tabular alignment for timecodes (`009.1.1`), BPM (`128.0`), dB (`-4.2`), Hz (`2.3k`), and ms (`280ms`), with programming ligatures disabled so operators always render literally.

### 2.2 Micro-Copy & Discoverability Discipline
- Give notes, waveforms, audible changes and the active edit scope priority over secondary metadata. In a narrow tile keep the subject and scope distinguishable. A trial names the version being heard and shows the affected uses before acceptance. Reserve the footer for navigation and brief feedback.
- A short dwell or explicit keyboard inspection reveals the full label, owner, value and units. Passive details leave the target visible, accept no clicks and disappear when a gesture begins or the subject changes. An explicitly opened [relationship inspector](lenses-and-interaction.md#following-a-relationship) can take focus and stay pinned. An essential action must remain discoverable without hover or knowledge of a radial shortcut.
- **Zero inline shortcut walls inside Lens bodies or chrome.** Never spend rows inside Arrange, Pattern, Rack, Mixer, Bank, Sample, Take, or Devices listing static keyboard instructions. Discoverability belongs in visual affordances (knob arcs, white gate-handle dots, `+`/`▸`/`×` glyphs, cursor shapes), the footer’s contextual status area, and the `?` Help overlay.
- **Zero cryptic bare-letter badges.** Every visible pill or toggle must be immediately self-explanatory. Group harmonic/transform operations (`P / L / R`, chords, quantize, subdivide) inside contextual radials with full labels rather than unexplained single-letter buttons.

### 2.3 Global UI Scaling Contract (`1.0×` Baseline Rule)
Every pixel dimension in this specification is a **`1.0×` (`100%`) logical baseline**. Every renderer, overlay, and pointer overlay MUST honor the global `ui_scale` (`0.85..=1.50`) and active `FontFamily`:

- **MUST scale proportionally via `Theme` (`font`, `space`, `scale_px` / `UiMetrics`):**
  - All font sizes, character advances, and line heights.
  - Global top/bottom chrome heights, tile headers, rail widths (`MATERIAL` tree, Arrange lane gutter, `§ FORM`), strip heights (Transform strips, `VEL` lane), Mixer strip widths, rotary dial radii, radial orbit & capsule dimensions, overlay row heights, pill dimensions, internal card paddings, and screen-space pointer thresholds (marking deadzone, port snap radius, drag slop).
  - **Viewport-ratio caps, never arbitrary narrow unscaled ceilings:** Chrome bars, rails, and overlays clamp against viewport proportions so compact windows at `150%` remain usable without arbitrary fixed pixel ceilings crushing `150%` text or controls.
  - **Live pointer overlays receive the same scaled `&Theme`** as the underlying frame (never an unscaled `1.0×` default theme).
- **Intentionally scale-invariant:**
  - Structural `1px` hairline borders, `1px` gridlines, and `2px`–`3px` edge accent bars remain crisp logical strokes rather than thickening into blurry multi-pixel bands at `150%`.
- **Single scaled geometry per Lens:** Each Lens computes one scaled `Geometry` struct shared by measurement, drawing, and co-emitted `HitMap` bounds so layout and hit-testing cannot diverge across `85%`, `100%`, and `150%`.
- **Verification rule:** GUI layout and widget changes must be visually verified via headless Metal/Vulkan GPU captures across **`85%`, `100%`, and `150%` `ui_scale`** and both dark and light themes (`StudioLight`).

Baseline spacing rhythm at `1.0×`: `6px` tile gap · `8–10px` card internal padding · `4–6px` control gap · `6px` panel/card corner radius (`radii.panel`) · full pill (`h/2`) for compact toggles · `3px`–`4px` for square keycap badges.

Beyond that rhythm, the table of lengths names these, each at its `1.0×` baseline. A *crisp* length stays the same at every scale.

| Name | `1.0×` | What it is |
|---|---|---|
| `Space::Tile` | `6px` | Between one tile and the next, and around them all. |
| `Extent::Ruler` | `22px` | A timeline's bar ruler. |
| `Extent::Lane` | `36px` | A lane of the Score. |
| `Extent::Strip` | `64px` | A mixer strip. |
| `Extent::Dial` | `36px` | The cell a compact dial is laid out in. |
| `Extent::Meter` | `8px` | A meter's breadth. |
| `Radius::Clip` | `4px` | The corners of an item on a lane. |
| `Target` | `20px` | The least a shape that can be pointed at is across, whatever it shows. |
| `DialTravel` | `160px` | How far a pointer travels to turn a dial from one end to the other. |
| `Chord` | `2px`, crisp | The longest straight piece a curve is drawn with. |
| `GridLeast` | `6px` | The closest two lines of a timeline's grid are drawn. |
| `Tick` | `6px` | How far a beat's tick reaches up a ruler. |
| `Over` | `4px` | How much of a meter's far end lights when its level is over the top. |
| `Hatch` | `6px` | The distance between the lines a hatched shape is drawn with. |
| `HatchLine` | `1px`, crisp | The width of each line a hatched shape is drawn with. |
| `Bloom` | `2.3px` | How far the light of a glowing shape spreads: the standard deviation of its blur. |
| `Thumb` | `4px` | How thick a scroll's thumb and its track are. |
| `ThumbLeast` | `24px` | The shortest a scroll's thumb is, however little of the scroll it stands for. |
| `ZoomTravel` | `120`, crisp | How far a wheel turns, with command held, to show half or twice as much of a timeline. A wheel's travel is the system's, so it is the same at every scale. |

---

## 3. Workspace Chrome Budget (`1.0×` Baselines)

### 3.1 Studio header · two fixed rows, 54 logical pixels total

Reserve both rows at every window width. The 54 px baseline applies at `100%` interface scale. Scale the combined height once and use the same row geometry for drawing and hit testing. Playback, recording, warnings and meter visibility must leave the tile boundaries in place.

| Row | Content and behavior |
|---|---|
| Upper · song and audio | Keep the song title and unsaved-change indicator together. Display the active audio device, DSP load and compact stereo Master meter. The device name opens **Devices → Audio**. Show audio alerts when relevant, including stream failures, overloads and xruns. |
| Lower · transport and performance | Keep Play/Pause beside the current musical position, tempo and time signature. Include key and loop context as width allows. Reserve room for active recording and live performance indicators. |

- **Global controls.** Keep `+ Tile`, playhead `Follow` and `?` available in the header. Layout presets live in the **Layout Presets** submenu of `Z` and in the Action Palette. Allocate no header space to preset pills or a dedicated workspace switcher.
- **Meter visibility.** In `Auto`, show the compact stereo meter when the Output monitor is hidden and hide it while Output is visible. Maximizing a sibling tile hides Output without closing it. `Always` and `Off` override that policy. The setting affects the meter only. DSP load and audio alerts remain independent.
- **Width pressure.** Shorten long names within their own bounds and omit optional transport detail before it crowds playback controls, active recording state or alerts. Never wrap into a third row. Use the visible bounds of each control for its pointer target.

### 3.2 Studio footer · one fixed row

Give the navigation breadcrumbs, status text and **Palette** button distinct regions. Each visible breadcrumb has its own click target and opens the corresponding point in the navigation trail. When space is short, preserve recent destinations and shorten the older end of the trail. Keep status messages and hover feedback on one line within their region, clear of the breadcrumb and Palette targets. Changing status or navigating deeper must never create a separate trail row or move the tiles.

### 3.3 Tile Header (`26px`)
Strict 5-slot budget:
1. `3px` semantic accent stripe.
2. `[Lens ▾]` pill opening the Lens switcher (`Score`, `Material Rack`, `Sound Rack`, `Mixer`, `Map`, plus utility Lenses).
3. **Target Name & Context** (e.g., `Build II · Arp Shimmer` or `Lead Synth · Macro Circuit`, at most one compact semantic tag; `R` opens single-line `InlineRename`).
4. Optional single lens-specific view toggle (e.g., `[§ Form]` on Score, `[Panel | Patchbay]` on Racks).
5. Right tile controls: `[Pin | Follow]` · `[+]` split · `[×]` close.

---

## 4. Core Widget Anatomy (Single Point of Truth)

Every widget below is implemented **once** in `crates/gui/src/widgets/` and composed across all Lenses and overlays. Lenses never re-implement rotary dials, meters, response plots, or grouped modal rows inline.

### 4.1 270° Rotary Dial
- **Compact Device Dial (`r = 13–17px` at `1.0×` — Rack cards, Transform bars, FX & Sample controls):**
  - Recessed circular cap with neutral hairline border (accent rim only on hover/active drag).
  - 270° track (`7:30` to `4:30`), semantic value arc (bipolar sweeps from `12:00` with center detent tick), crisp outer-rim position dot (never crossing centered text).
  - **Compact formatted value centered inside the ring** (provided by `cadence-app`/`cadence-core` formatting — never re-parsed in `cadence-gui`); **short parameter label cleanly centered below**.
  - **Modulation / Macro indication:** Live modulation draws as a violet arc overlay along the ring; active macro/MIDI/curve bindings display a **`4px` violet corner dot** in the top-right of the dial cell — never prepending binding tags into narrow label slots. Full binding details appear in the bottom echo bar on hover and in the `Q` / `Right-Click` Bind Pie.
- **Hero Dial (`r = 22–30px` at `1.0×` — Macros Lens, Expanded Module Stage):** Same geometry scaled up with full formatted value inside and parameter name + binding subtitle cleanly below.

A placed phrase links to the instrument that plays it. The Score inline bar and the Material Rack mode bar share one Sound Rack link. Include the instrument name when it fits. Keep the navigation arrow visible with a long name. At narrow widths retain the lens label before hiding the link. Keep the existing timing and authorship controls reachable.

### 4.2 Unified Rack Shell — Sound Rack & Material Rack
Both **Sound Rack** and **Material Rack** share one visual grammar (`Panel | Patchbay` header, clickable horizontal stage strip, bypass/uses indicators, typed-port `Patchbay`, and terminal `Out` strip):

- **Sound Rack `Panel` (`[PINS Quick]` Macro Circuit & Module Editor):**
  - **Top clickable chip strip:** Starts with **`[PINS Quick]`** (curated Macro Circuit overview) followed by every individual module chip (`[VCO A]`, `[Filter]`, `[VCA]`, `[Amp Env]`, …, `[Out]`).
  - **`[PINS Quick]` (Macro Circuit overview):** L2 pinned module cards (`6px` radius, neutral `1px` `border.hairline`, `2px` colored top accent stripe, clear header click zone for Drill-In) showing clean L0 2D plot wells (waveform/Bode/ADSR/transfer curves with white interactive handles and **zero floating scope insets**) and each module's curated pinned dials grouped directly on its own card, plus the terminal `OUT` card. Multi-zone Voice Racks display their 2D `Zones` / voice-card grid cleanly.
  - **Focused module editor (Drill-In):** Clicking any module chip (or card header from `[PINS Quick]`) opens that module's full-width editor directly beneath the chip strip — matching Material Rack's `Panel` layout 1:1 — with amber pin dots marking controls pinned onto `[PINS Quick]` and `Pin Quick Panel` in the module radial.
- **Material Rack `Panel` (Section Input, Stage Chip Strip, Focused Stage Editor & Pinned Stage Monitors):**
  - Group [playable controls](arrangement-space.md#musical-controls-on-an-output) by output. Show when the selected use supplies a different value and let the musician follow each control to its stage. Label direct graph references separately from placed uses. A stage feeding two outputs can have a different number of audible occurrences.
  - No separate knob-pinning `PINS Quick` tab is required: the top clickable stage strip opens each stage's full-width editor directly beneath it.
  - **Collapsible `Trace step` provenance ribbon.** Show the main input, side inputs and result for the held occurrence. Distinguish a rest produced by a stage from a placement covered by Silence. Use the [Afterglow examples](../guide/02-patterns-and-algebra.md#trace-a-missing-note) to verify both cases.
  - **Horizontal stage strip + `Side Inputs` pills:** Left-to-right chain cards (`NOTES`, `FOLLOW`, `ARP`, `SHAPE`, `MASK`, `VELOCITY`, etc.) displaying live miniature sparklines, bypass state, and `+ Stage` insertion, with typed `Side Inputs` pills (`Harmony Degrees`, `Accent Normalized`, `Pulse Mask Rhythm`) directly beneath.
  - **Full-width focused stage editor:** Clicking any stage card or side-input pill opens its native editor immediately below:
    - `Notes`: **Pill-rounded piano roll (`radius = min(h/2, 6px)`)** with translucent step silhouette (`~16%`) + velocity-modulated filled gate capsule (`~88%`) + crisp **right-edge white gate-handle dot (`r = 2.5px` at `1.0×`)**, scale-degree row tinting, melodic contour filament, tuplet brackets, synced `VEL` strip, and opt-in **`Phrase Bloom`** 10-petal continuation halo.
    - `Rhythm`: Step trigger grid with sub-step markers.
    - `Values`: Step/ramp curve editor with draggable breakpoints.
    - `Transform` (`Apply` / `Variation`): Stage controls (shared rotary dials/selectors), `Bypass`, clickable **`Uses N`** consumer pill (cross-highlighting all consuming placements on the Score), and side-by-side **`INPUT → OUTPUT`** live musical diff with independent audition triggers.
  - **Pinned live stage monitors (default: `Placement Out`):** Compact time-aligned live output strip(s) docked at the bottom of the Material Rack (pure Lens UI state, zero schema on `Node`). **`Placement Out`** is pinned by default (showing computed notes and hatched/amber `Silence` spans for the active Section visit); musicians can optionally pin 1–2 additional intermediate/context stages (or unpin `Out` for maximum Piano Roll height) to watch downstream musical results live while editing upstream sources.
- **Shared `Patchbay` & `Map` (`CableGraph`):**
  - Both Material Rack `Patchbay` and Sound Rack `Patchbay` (plus project-wide `Material Map` / `Signal Map`) use one dotted-grid typed-port node-and-wire canvas (`Notes`, `Degrees`, `Normalized`, `Rhythm` ports in Material; `Audio`, `CV`, `Pitch`, `FM`, `Trig` ports + arc-length-dashed `z-1` feedback cables in Sound) with smooth horizontal pan/fit when tiled at narrow widths.

### 4.3 Mixer `Out` Strip & Routing Gutter
- **Uniform Sound Rack `Out` strip:** Every Sound Rack (`Voice`, `Bus`, `Return`, `Master`) projects one consistent strip: top identity/color bar, compact processor/FX slot chips, parallel send slots, stereo pre/post meter with peak hold + `0 dB` hairline + `hot`/`clip` LEDs, console power-taper fader (`+6 dB` headroom, `0.0 dB` detent at `75%`), pan dial, and `[M]` / `[S]` micro-buttons.
- **Selective routing cables:** Bottom routing gutter draws Bezier cables strictly for the selected or hovered strip (avoiding permanent visual spaghetti across large projects).
- A compact route preview distinguishes direct connections from paths through hidden stages. Indicate omitted inputs and destinations with a count or named endpoint. A clipped wire must never imply that a connection ends at the tile edge. Preserve the selected path while exploring a neighbor.

### 4.4 Score Clips, Lane Gutter, `Compare` & Inline `Placement` Bar
- **Lane headers:** `3px` lane color stripe, lane title, target Voice Sound Rack subtitle, rounded `[M]` / `[S]` micro-buttons (neutral when off; amber `M` / cyan `S` when active), compact stereo meter bar, and an inline **`+ Lane`** button docked below the last lane row.
- **Placement clips & `Silence`:** Rounded translucent tinted body (`~18%` lane accent over L1), `2px` solid top accent bar, quiet `1px` neutral hairline border (brightening on hover, selection, or Material Rack `Uses` cross-highlight), crisp title + reuse indicator, inline musical preview, and hatched explicit `Silence` overlays.
- **`Compare` overlay:** When active for a Material Rack transform stage, renders the stage's input (outlined) and output (filled) simultaneously on the Score clips.
- **Collapsible `§ Form` rail & inline `Placement` bar:** Section headers/form rail above the timeline; compact bottom placement bar exposing step navigation, trace status (`Material rest` / `Explicit Silence`), `Loop`, `Compare`, inline `Placement` properties (`Start`, `Length`, `Slip`, `Pitch`, `Silence`), `Edit scope`, and `Replace…`.

### 4.5 Unified Dwell-Free Capsule Radial
- **Visual anatomy:**
  - Calm full-viewport scrim (`~40%` dark / `~18%` light) + subtle **dashed** orbital guide ring.
  - **Crown cleanly above the outer top petal** (`orbit_top - crown_h - space.md`) displaying breadcrumb trail `Target ▸ Sub-Ring` and inline `= <buf>▏` exact entry — never colliding with petals.
  - **Circular center hub (`r = 18px` at `1.0×`, scaled):** hollow **dashed** cancel circle (switching to rose `×` when cursor retreats inside deadzone) on root rings; solid circular cyan `[←]` Back button on sub-rings.
  - **Aiming ray:** Clean straight amber (inside deadzone) → emerald (armed) vector ray with glowing cursor tip dot.
  - **Uniform capsules (`~152px × 38px` at `1.0×`, `8–10px` radius):** Lifted opaque elevated fill, **inset `3px` left vertical semantic color strip** (sculpt amber, primary cyan, sub-ring/transform violet, destructive red), and a **subtle semantic-tinted `1px` resting border** so capsules carve cleanly out from busy backgrounds; **only the aimed/hovered petal illuminates** with a bright accent rim, tinted lift, and subtle glow.
  - **Sculpt parameter petals:** Embed a **mini 270° circular arc gauge** (`r = 10px` at `1.0×`, with inner violet live-modulation arc) on the left of the capsule for uniform ring symmetry and cohesion with rotary dials.

### 4.6 Unified Scrollable Overlay Sheet (`OverlaySheet`)
- All Tier 2 and Tier 3 modal overlays compose one shared scrollable sheet primitive supporting `SinglePane` and `SplitPane` (`Earned-Split`) layouts:
  - Consistent scaled header (title, optional category/tab strip with overflow handling, close affordance), scrollable inner viewport with synchronized thumb/track scrollbar and wheel/trackpad scrolling, wrapped subtitles that never clip descenders, and pointer-first action buttons (`Load`, `Audition`, `Save`, `Fork`, `Cancel`).
  - Zero per-overlay custom grouped-row renderers or duplicated scroll math.

---

## 5. `DisplayList` Z-Order & GPU Pipeline Contract

- **Three ordered layers:** `Base` (tiled Lenses & chrome) → `BaseFloat` (floating HUDs/badges bloomed cleanly above base text) → `Overlay` (crisp, bloom-free modals, radials, and popovers above scrim).
- **Single painter's order:** Quads (`sdf_quad.wgsl`), curves/waveforms (`scope.wgsl`), and `Slug` vector text (`slug.wgsl`) emit into one ordered command stream per layer, coalescing adjacent same-kind, same-clip batches while preserving exact draw order.
- **Scoped clipping only:** Clip pushes are exposed exclusively via scoped closure API (`dl.with_clip(rect, |dl| ...)`) so unbalanced clip stacks are unrepresentable.
- **3-stage HDR render pass (`Rgba16Float`):** Main + selective emissive MRT pass → half-resolution separable Gaussian bloom (`bloom.wgsl`) → additive composite + crisp `Overlay` layer.
- **Settling event loop:** Live rendering stays active while audio/visual telemetry or animations are active and always renders one final settling frame on `active → idle` transition so meters and playheads rest cleanly.
