# Cadence Design System

Canonical visual language, widget anatomy, surface taxonomy, and direct-manipulation specification for `cadence-app` and `cadence-gui`. Every deck, tile, widget, overlay, and theme token must conform to this document.

---

## 1. Visual Philosophy & Surface Elevation

Cadence is a precision musical instrument: calm architectural structure supporting high-clarity live musical signal.

### 1.1 Quiet Structure, Loud Signal
- **Structure stays neutral.** Tile frames, inactive tabs, resting module cards, resting radial capsules, tree cards, and split gutters use muted neutral hairline borders (`theme.border.hairline` / `theme.border.subtle`).
- **Color is reserved for musical meaning and active state:**
  1. **Active focus, hover, or drag:** Only the focused tile border, active tab, aimed radial petal, or hovered/dragged control illuminates with an accent rim or surface lift.
  2. **Musical signal & data:** Notes, clips, waveforms, filter curves, envelope shapes, meters, playhead, and active modulation arcs carry semantic color.
  3. **Health & destructive states:** Clipping, audio overload, missing assets, and destructive actions.
- **No competing outlines:** Never wrap all inactive tabs, resting cards, or resting radial petals in full-saturation colored borders simultaneously. Identify resting cards and items using a subtle `2px`–`3px` edge accent bar, colored dot, or tinted value readout while keeping the outer border neutral.

### 1.2 Five-Level Elevation Ramp
All colors derive strictly from `&Theme` tokens (`crates/gui/src/theme.rs`), preserving legibility and visual hierarchy across `CadenceDark`, `MidnightNeon`, and `StudioLight`:

| Level | Token | Role |
|---|---|---|
| **L0 — Recessed Well** | `surface.recessed` | Workspace gutter backdrop, 2D plot wells, piano-roll grid canvas |
| **L1 — Tile Surface** | `surface.canvas` | Tile body container, docked rails (`MATERIAL`, `§ FORM`) |
| **L2 — Elevated Card / Header** | `surface.header` / `surface.elevated` | Global bars, tile headers, resting module cards, tree cards |
| **L3 — Interactive Control** | `pill_colors` / dial caps | Resting pills, knob caps, clip bodies |
| **L4 — Floating Overlay** | `glass.fill_top/bottom` + `overlay_scrim` | Radial menus, compact popovers, Action Palette, File Hub, library browsers, Help |

---

## 2. Typography, Slug GPU Vector Text & UI Scaling Contract

### 2.1 Textureless `Slug` GPU Vector Pipeline
- `skrifa` is used **exclusively** for OpenType table parsing, em-normalized metric extraction (`FontMetrics`), and quadratic Bézier outline extraction at initialization and on-demand glyph compilation (`crates/gui/src/font.rs`).
- **100% of on-screen text renders through the textureless `Slug` WGSL GPU vector shader** (`crates/gui/src/gpu/slug.wgsl`). Zero bitmap font atlases or CPU glyph rasterization are permitted.
- Embedded dual-monospace families (`Intel One Mono`, `JetBrains Mono`) provide natural tabular alignment for timecodes (`009.1.1`), BPM (`128.0`), dB (`-4.2`), Hz (`2.3k`), and ms (`280m`). Visual hierarchy relies on `FontTokens` sizes (`title`, `body`, `small`, `caption`, `micro`, `nano`), regular vs bold weight, and contrast.

### 2.2 Micro-Copy & Discoverability Discipline
- **No inline shortcut walls inside deck bodies.** Never burn a row inside Rack, Pattern, Mixer, or Arrange tiles listing static keyboard instructions. Discoverability belongs in visual affordances (knob arcs, white gate-handle dots, `+`/`▸`/`×` glyphs, cursor shapes), the live contextual bottom echo strip, and the `?` Help Guide.
- **No cryptic bare-letter badges.** Every visible pill or toggle must be immediately self-explanatory. Group harmonic/transform operations (`P / L / R`, chords, quantize, subdivide) inside contextual radials with full labels rather than unexplained single-letter buttons in deck headers.

### 2.3 Global UI Scaling Contract (`1.0×` Baseline Rule)
Every pixel dimension specified in this document is a **`1.0×` (`100%`) logical baseline**. All renderers MUST respect the global `ui_scale` setting (`0.85..=1.50`):

- **MUST scale proportionally via `theme.scale_px(base)` / `UiMetrics` / `scaled_chrome_heights`:**
  - All font sizes (`FontTokens`), character advances, and line heights (`UiMetrics`).
  - Global top/bottom chrome heights, tile header heights, rail widths (`MATERIAL` tree, Arrange lane gutter, `§ FORM`), strip heights (Transform Split strips, `VEL` lane), Mixer strip widths, rotary dial radii, radial orbit & capsule dimensions, pill heights, and internal card paddings.
  - **Viewport-ratio caps:** Chrome bars, rails, and floating overlays must clamp against viewport dimensions so compact windows at `150%` scale never crush the musical workspace or overlap hit targets.
- **Intentionally scale-invariant:**
  - Structural `1px` hairline borders, `1px` gridlines, and `2px`–`3px` edge accent bars remain crisp logical strokes rather than thickening into blurry multi-pixel borders at `150%`.
- **Verification rule:** Layout and GUI changes must verify legibility and zero overlapping hit regions at **`85%`, `100%`, and `150%`** `ui_scale`.

Spacing rhythm at `1.0×`: `6px` tile gap · `8–10px` card internal padding · `4–6px` control gap · `6px` panel/card corner radius (`radii.panel`) · full pill (`h/2`) for top-bar presets & compact toggles · `3px`–`4px` for square keycap badges.

---

## 3. Workspace Chrome Budget (`1.0×` Baselines)

### 3.1 Single-Row Global Top Studio Bar (`36px`)
- **Left:** `CADENCE` mark · Play/Pause · Rec · compact **Transport Pill** (`009.1.1 · 128.0 BPM · D4 Minor · Loop` — clicking tempo/key/meter opens direct editing).
- **Center:** Workspace Preset Pills (`Compose | Sound Design | Mix | Song Map` + `+ Tile`).
- **Right:** Audio health badge (**shown only** on audio error, DSP overload, or XRUN — hidden when healthy) · compact stereo Master peak meter + dB readout (click opens audio/output details) · `[?]` Help pill.

### 3.2 Single-Row Global Bottom Echo Bar (`24px`)
- **Left:** Active studio mode pill (`COMPOSE` / `SOUND` / `MIX` / `JAM`).
- **Middle:** Live 1-line contextual hover guidance and action feedback (e.g., last edit with `Cmd/Ctrl+Z undoes`, or hover affordance for the control under the cursor).
- **Right:** Project name / dirty dot (`●`) clickable to open File Hub · compact Action Palette pill (`` ` / Cmd+K ``).

### 3.3 Tile Header (`26px`)
Strict 5-slot budget:
1. `3px` semantic accent stripe.
2. `[Lens ▾]` pill opening the 8-petal `TileLens` switcher.
3. **Target Name** (with at most one compact semantic tag such as `×3` linked count or meter; `R` opens lightweight inline rename).
4. Optional single lens-specific rail toggle (e.g., `[Tree]` on Pattern, `[§ Form]` on Arrange).
5. Right tile controls: `[Pin | Follow]` · `[+]` split · `[×]` close.

---

## 4. Core Widget Anatomy (Single Point of Truth)

Every widget below is authored once in `crates/gui/src/widgets/` and composed across all decks.

### 4.1 270° Rotary Dial (`widgets/rotary_dial.rs`)
- **Compact Device Dial (`r = 13–17px` at `1.0×` — Rack cards, Transform bars, FX pods):**
  - Recessed circular cap with neutral hairline border (accent rim only on hover/active drag).
  - 270° track (`7:30` to `4:30`), semantic value arc (bipolar sweeps from `12:00` with center detent tick), crisp outer-rim position dot (never crossing centered text).
  - **Value centered inside the ring** (`2.3k`, `22%`, `6ms`, `+0st`, `C`); **short parameter label cleanly centered below** (`Cut`, `Res`, `Drv`, `Atk`, `Dec`, `Sus`).
  - **Modulation / Macro indication:** Live modulation draws as a violet arc overlay directly along the ring; active macro/MIDI/curve bindings display a **`4px` violet corner dot** in the top-right of the dial cell — never prepending `M1..` text into the label slot where it collides on narrow cards. Full binding info displays in the bottom echo bar on hover and in the `Q` / `Right-Click` Bind Pie.
- **Hero Dial (`r = 22–30px` at `1.0×` — Macros Deck, Expanded Module Stage):** Same geometry scaled up with full formatted value inside and parameter name + binding subtitle cleanly below.

### 4.2 Module Card (Macro Circuit & Drill-In)
- **Resting frame:** L2 card surface, `6px` radius, neutral `1px` `border.hairline`, and a thin `2px` colored top accent stripe (no bright 4-sided neon outline when idle).
- **Clean 2D plot well:** L0 recessed background, crisp waveform/Bode/ADSR curve, interactive white control handle dot(s), and **zero floating scope insets occluding module curves**.
- **Control footer:** Max 3–4 comfortably spaced rotary dials/switches per card width.
- **Circuit wiring:** Circular left-in / right-out port jacks connected by quiet cubic Bézier signal/CV cables (highlighting on hover or active drag).

### 4.3 Arrange Clips & Lane Gutter
- **Lane headers:** `3px` lane color stripe, lane title, instrument subtitle, rounded `[M]` / `[S]` micro-buttons (neutral when off; amber `M` / cyan `S` when active), compact stereo meter bar, plus an inline **`+ Lane`** button docked below the last lane row.
- **Placement clips:** Rounded translucent tinted body (`~18%` lane accent over L1), `2px` solid top accent bar, quiet `1px` border (brightening on hover/selection), crisp title + `×N` linked-reuse badge, and inline musical content preview (melodic contour polyline, drum hit density bars, or value curve).

### 4.4 Pattern Lens — Material Tree Rail, Piano Roll & Phrase Bloom Halo
- **Material Tree Rail (`176px` at `1.0×`, collapsible):**
  - Header: `▾ MATERIAL` toggle + **`+ New`** (standalone root material) + **`+ Branch`** (non-destructive child transform/variation).
  - Continuous vertical connector spine linking `UPSTREAM` → `ACTIVE` → `BRANCHES` cards, with neutral borders on resting stages, focused accent border strictly on the active stage, and live `×N` / `→N` fan-out badges.
- **Piano Roll Notes:**
  - **Pill-rounded notes (`radius = min(h/2, 6px)`)** with dual-layer rendering: faint translucent step-slot silhouette (`~16%` opacity) + solid filled gate capsule (`~88%` opacity, velocity-modulated) + crisp **right-edge white gate-handle dot (`r = 2.5px`)** indicating quantized tail drag.
  - Subtle scale-degree row tinting (root row gently highlighted), quiet bar/beat gridlines, thin Bézier melodic pitch-contour filament (`~32%` opacity), tuplet brackets (`╰3╯`), and synced bottom `VEL` lollipop stem strip.
- **Opt-In On-Canvas `Phrase Bloom` Continuation Halo:**
  - Toggled via the Pattern toolbar **`[Bloom]`** pill or **`Middle-Click`** on editable `Notes` patterns.
  - 9-petal circular continuation halo anchored near the focused note, mapped to the stationary left-hand cluster (`W E R T` ↑ Step/Skip/5th/Oct, `S D F G` ↓ Step/Skip/5th/Oct, `A` Repeat, `X` Rest, `1..4` duration, `.` dot, `Z` voicing cycle).
  - Styled with quiet neutral dark capsules, clear pitch preview (`F4 · Step ↑`), subtle dashed orbit guide, and selective hover/active highlight.

### 4.5 Unified Dwell-Free Capsule Radial (`widgets/radial_halo.rs`)
- **Interaction:** Dwell-free marking menu (`Right-Hold` or `Q/G/T/V/Z` hold aims sectors and fires on release; quick tap parks open; `< 18px` center cancels on root or clicks `[←]` Back on sub-rings; `Left-Drag` deliberately adjusts Sculpt petals; `Alt+Click` resets; `Right-Click` on a Sculpt petal opens Bind sub-ring; `=` opens inline exact entry in the Crown).
- **Visual anatomy:**
  - Calm full-viewport scrim (`~40%` dark / `~18%` light) + subtle dashed orbital guide ring.
  - **Crown cleanly above the outer top petal** (`orbit_top - crown_h - 10px`) displaying breadcrumb trail `Target ▸ Sub-Ring` and inline `= <buf>▏` exact entry — never colliding with petals.
  - **Circular center hub (`r = 18px` at `1.0×`):** hollow dashed cancel circle (turning rose `×` when cursor retreats inside deadzone) on root rings; solid circular cyan `[←]` Back button on sub-rings.
  - **Aiming ray:** Clean straight amber (inside deadzone) → emerald (armed) vector ray with glowing cursor tip dot.
  - **Uniform capsules (`~152px × 38px` at `1.0×`, `8–10px` radius):** Match our Material Tree card language — lifted opaque elevated fill, **inset `3px` left vertical semantic color strip** (sculpt amber, primary cyan, sub-ring/transform violet, destructive red), and a **subtle semantic-tinted `1px` resting border** so capsules carve cleanly out from dark waveforms, grids, and faders; **only the aimed/hovered petal illuminates** with a full bright accent rim, stronger tinted lift, and subtle glow.
  - **Sculpt parameter petals:** Embed a **mini 270° circular arc gauge** (`r = 10px` at `1.0×`, with inner violet live-modulation arc) on the left of the capsule for uniform ring symmetry and visual cohesion with rotary dials.

---

## 5. Direct-Manipulation, Quantization & Zero-Modal Creation

Everyday musical sketching never requires navigating a multi-pane modal wizard:

| Intent | Primary Direct Gesture | Secondary / Power Path |
|---|---|---|
| **Create & place new Pattern** | **Double-click** an empty spot on any Arrange lane → creates a bar/section-length `Notes` pattern, places it at that bar, and opens it in Pattern (1 atomic undo). | `Q` / `Right-Click` on empty lane → `New Pattern Here` or `Place Existing…` |
| **Add Lane + Sound** | Click inline **`+ Lane`** at bottom of Arrange lane gutter → adds a ready-to-play Lane + Synth Rack in 1 click. | Preset Browser / Action Palette |
| **Create fresh root Material** | Click **`+ New`** in Pattern `MATERIAL` tree rail → creates a standalone `Notes` / `Rhythm` / `Values` root material immediately. | `+ Branch` radial for derived children |
| **Rename any entity** | Press **`R`** (or radial `Rename`) → **lightweight single-line `InlineRename` popover** (`~320 × 64px` at `1.0×`, `Enter` commits, `Esc` cancels). | — |
| **Paint & resize Note** | **Click-drag** empty Piano Roll paints a step-quantized note; **dragging the right-edge gate dot** snaps gate to grid increments (`0.25` / `0.5` / `1.0` step) by default; hold **`Alt`** (or **`Shift`** `0.1×` fine) for free continuous gate. | `Q` Note Pie → `Gate` sculpt / `=` exact |
| **Quantize Notes** | **`Q` / `Right-Click`** in Pattern `Notes` → **`Quantize`** (`Snap Start`, `Snap Gate`, `Quantize Both`) on active note, marquee selection, or whole pattern. | Action Palette `Quantize` |
| **Reorder FX / Bind Mod** | Drag FX cards or `Q` Pie `Move Earlier` / `Move Later`; `Q` / `Right-Click` on any dial → `Bind` sub-ring. | Action Palette |

---

## 6. Authoritative Surface & Mode Taxonomy

### 6.1 Base Workspace Modes (Strictly 2)
- **`Normal` (Studio):** Permanently modeless direct-manipulation workspace. Every note, clip, dial, fader, curve handle, cable, and rail is immediately live to pointer input.
- **`Jam`:** Live performance QWERTY-instrument and scene-launch performance layer (`Cmd/Ctrl+J` or `G` Pie).

*(No modal step-insert mode exists.)*

### 6.2 Sanctioned Overlay Surfaces
Overlays fall into three strict tiers — never inflate a Tier 1 interaction into a Tier 3 modal:

1. **Tier 1 — Transient Pointer / Micro-Popovers:**
   - **`Radial`** (dwell-free marking & sculpt pie)
   - **`ValueInput` / `InlineRename`** (single-line numeric or name entry popover, `~320 × 64px`)
   - **`Picker`** (compact contextual filterable choice list)
   - **`Confirm`** (compact yes/no destructive/unsaved confirmation)
2. **Tier 2 — Command & Inspection Popovers:**
   - **`Palette`** (fuzzy command launcher, `` ` `` / `Cmd+K`)
   - **`SongProperties`** (song title, key/scale, tempo, meter)
   - **`EventInspection`** (evaluated event provenance inspector)
   - **`Diagnostics`** (`Inspect` / `Assets` live health & reload sheet)
3. **Tier 3 — Full Studio Sheets (Justified Multi-Field / Auditioning Surfaces Only):**
   - **`FileHub`** (projects, templates, examples, WAV/bundle export)
   - **`Browser` / `PresetBrowser` / `GrooveBrowser`** (split auditioning asset libraries)
   - **`Settings`** (Audio/MIDI hardware, Theme, Font, UI Scale)
   - **`Help`** (tabbed reference guide)
   - **Focused Capture/Export & Advanced Algebra Sheets:** `Bounce`, `Record`, `SavePreset`, `FreezeNode`, and advanced `Authoring` (`Euclidean`, `Seed`, `Follow`, `Concat`, `Stack`) — never used for simple creation, renaming, or slot reordering.
