# Textureless Slug GPU Text, Vector Micro-Icons & Co-Emitted `HitMap` Renderer

This specification defines Cadence's native GPU presentation engine (`crates/gui`): a textureless, analytic quadratic-Bézier vector text and micro-icon renderer built on `skrifa`, `wgpu`, and Eric Lengyel's Slug algorithm (`slug.wgsl`), interleaved in single-pass painter's order with SDF quads and anti-aliased curves inside one `DisplayList`, paired with exact font-derived `UiMetrics` / `FontTokens` and a co-emitted immediate-mode `HitMap`.

> **Related specifications:** [Workspace & Interaction](workspace-and-interaction.md) · [Unified Graph Model](graph-model.md) · [DSP & Audio Engine](dsp-and-audio-engine.md) · [Protocols & Persistence](protocols.md) · [Verification](../verification.md)

---

## 1. Crate Purity, Portability & Attribution

### 1.1 Strict `crates/gui` Boundaries
- **Zero domain dependency:** `cadence-gui` has zero dependency on `cadence-core` and performs zero host filesystem or OS font I/O. All view snapshots, formatted readouts, meter normalizations, and pure display enums enter strictly through `cadence_app::view::prelude`.
- **Zero raster font atlas stack:** Font parsing uses `skrifa = "0.50"` over embedded static TTF font slices (`JetBrainsMono-Regular.ttf`, `JetBrainsMono-Bold.ttf`, and optional `Intel One Mono`). There are zero raster glyph atlases, zero runtime shaping caches, zero OS font fallback scans, and zero third-party text-layout engines.
- **Native + `wasm32` WebGPU portability:** `slug.wgsl` binds strictly two read-only storage buffers in `@group(1)` alongside `@group(0)` viewport globals, keeping every pipeline compatible with Metal, Vulkan, DX12, and browser WebGPU.
- **Zero hardcoded RGBA outside `crates/gui/src/theme.rs`:** Every surface, wire, text, icon, and bloom color comes strictly from `&Theme` (`CadenceDark`, `MidnightNeon`, `StudioLight`).

### 1.2 Algorithm Attribution & License
Cadence's `crates/gui/src/gpu/slug.wgsl` implements Eric Lengyel's Slug algorithm (`http://sluglibrary.com/`). Eric Lengyel dedicated US Patent #10,373,352 to the public domain in March 2026 and released the reference Slug shaders under the MIT License (`Copyright (c) 2017-2026, Terathon Software LLC`, `github.com/EricLengyel/Slug`). The MIT copyright and public-domain attribution notice is preserved verbatim in the header of `crates/gui/src/gpu/slug.wgsl`.

---

## 2. Exact Font Metrics, `UiMetrics` & `FontTokens` (`crates/gui/src/metrics.rs`)

All typography and layout measurements derive mathematically from embedded font metadata extracted once at startup via `skrifa::FontRef` and `skrifa::MetadataProvider`:

- **Extracted Face Metrics (`FontMetrics`):** `units_per_em`, `ascent_em`, `descent_em`, `leading_em`, `cap_height_em`, and exact monospace `advance_em` (verified identical between Regular `400` and Bold `700` faces — zero hardcoded width ratios).
- **Zero Programming Ligatures:** Codepoints map directly via `cmap` without OpenType contextual/ligature substitution so key hints and musical operators (`-/=`, `!=`, `->`, `</>`) always render as distinct monospace glyphs with deterministic `O(1)` column widths (`chars * advance_em * font_px`).
- **Selectable Monospace Faces:** `JetBrains Mono` (default) and `Intel One Mono` are selectable live in `Settings [1] Theme & UI` (`g,`).
- **`FontTokens` & `UiMetrics`:**
  ```rust
  pub struct FontTokens {
      pub title: f32,
      pub body: f32,
      pub small: f32,
      pub caption: f32,
      pub micro: f32,
  }
  ```
  `UiMetrics::for_viewport(viewport, ui_scale, &font_metrics)` computes scaled `FontTokens`, row heights, chrome heights, and sheet `label_w` (`156–240 px`) using the user's configured **`UI Scale` (`85%..150%`)**, guaranteeing zero label truncation and zero horizontal jitter across `1440×900` and `2560×1440` displays at `1×` and `2×` DPI.

---

## 3. Normalized Em-Space & `SlugBuilder` Compilation (`crates/gui/src/font.rs`)

### 3.1 Normalized Y-Up Em-Space Convention
Every glyph outline and custom vector micro-icon compiles into **Y-up em-space** (`1.0` unit = `units_per_em`, baseline at `y = 0.0`, ascender `> 0`, descender `< 0`):
- Font outlines normalize via `em_pt = [font_x / upem, font_y / upem]`.
- Custom `IconId` contours authored in `[0, 1] × [0, 1]` Y-up unit space map vertically into `[0.0, cap_height_em]` and center horizontally within `advance_em` so icons align optically on any text baseline.
- On screen (Y-down physical pixels), an instance with baseline-left `origin_px`, horizontal basis `axis_x` (`+1.0 em X`, length `px_per_em`), and vertical basis `axis_y` (`+1.0 em Y` pointing up, `[0.0, -px_per_em]` for upright text) projects any em-space point `em` via:
  $$p_{\text{phys}} = \text{origin\_px} + \text{axis\_x} \cdot \text{em}_x + \text{axis\_y} \cdot \text{em}_y$$

### 3.2 `skrifa` Outline Extraction & Quadratic Promotion
`SlugBuilder` implements `skrifa::outline::OutlinePen` invoked with `DrawSettings::unhinted`:
- `line_to` promotes straight contour segments to exact midpoint quadratic Béziers (`p1 = 0.5 * (p0 + p2)`).
- `quad_to` records TrueType quadratic Béziers verbatim in em-space.
- `curve_to` recursively subdivides any CFF/OTF cubic Béziers into quadratics within `1e-4 em` tolerance.
- `close` closes open sub-paths cleanly whenever `(start - curr)` exceeds `1e-5 em`.

### 3.3 Dual-Axis Acceleration Bands & `@group(1)` Storage Buffers
Compiled outlines for Regular, Bold, and all `IconId` micro-icons live in two read-only `wgpu::BufferUsages::STORAGE` buffers bound at `@group(1)`:

1. **`@group(1) @binding(0) var<storage, read> slug_curves: array<SlugCurve>;`** (`32 B` stride):
   ```rust
   #[repr(C)]
   #[derive(Clone, Copy, Debug, Pod, Zeroable)]
   pub struct SlugCurve {
       pub p01: [f32; 4],    // (p0.x, p0.y, p1.x, p1.y) in em-space
       pub p2_pad: [f32; 4], // (p2.x, p2.y, 0.0, 0.0) in em-space
   }
   ```
2. **`@group(1) @binding(1) var<storage, read> slug_bands: array<u32>;`** (`4 B` per word):
   Each non-empty glyph or icon stores `2 * BAND_COUNT` (`16` words for `BAND_COUNT = 8`) of band headers followed by flat `u32` curve indices into `slug_curves`:
   - **Horizontal bands (`base + 0 .. base + 8`):** Partition `[em_min_y, em_max_y]` into `8` equal strips. Each header packs `(list_offset_from_base & 0xFFFF) | ((curve_count & 0xFFFF) << 16)`. Curves inside each horizontal band are sorted in **descending order of `max(p0.x, p1.x, p2.x)`** for early `+X` ray exit. Degenerate flat horizontal curves (`p0.y == p1.y && p1.y == p2.y`) are omitted.
   - **Vertical bands (`base + 8 .. base + 16`):** Partition `[em_min_x, em_max_x]` into `8` equal strips with the same packed header format. Curves inside each vertical band are sorted in **descending order of `max(p0.y, p1.y, p2.y)`** for early `+Y` ray exit. Degenerate flat vertical curves (`p0.x == p1.x && p1.x == p2.x`) are omitted.
   - **Band-Seam Overlap Padding (`±1e-4 em`):** When assigning curves to horizontal and vertical bands, each curve's axis extent `[min, max]` is expanded by `±1e-4 em` before computing overlapping band indices. This eliminates single-pixel ray misses along curves that lie tangentially or exactly on a band boundary.

### 3.4 Fast Pre-Compiled Lookup & Incremental Unicode Watermark (`SlugFontAtlas`)
- **Zero-hash ASCII hot path:** ASCII `0x20..=0x7E` compiles at startup into a flat `[CompiledGlyph; 95]` array per face, alongside Cadence's core symbol vocabulary (`·→↪›▸●▏⌥✓–—…←↓−≤≥■□▲▶▼◀◆◇◈◉♭♯°±Δ∥↩↔∾✶§⊕⟲¹²³⁴⁵⁶⁷⁸⁹╰╯`) and all `IconId` contours.
- **On-demand Unicode & incremental GPU upload:** `SlugFontAtlas` retains the embedded `&'static [u8]` font slice so any unseen Unicode glyph encountered in user project titles or filenames compiles once via `ensure_char`, appending into `slug_curves` / `slug_bands`. `GpuRenderer` tracks `uploaded_curves_len` and `uploaded_bands_len` watermarks to upload appended tails incrementally with zero steady-state allocations or buffer rebuilds.
- **Headless CPU testing:** `SlugFontAtlas` is shared between `DisplayList` recording and `GpuRenderer` without requiring a GPU device, making outline extraction, metrics, and layout 100% unit-testable headlessly.

---

## 4. Unified Vector Micro-Icons (`crates/gui/src/icon.rs`)

Musical roadmap symbols and studio UI glyphs are authored as crisp quadratic-Bézier contours in `[0, 1] × [0, 1]` Y-up unit space and compiled through `SlugBuilder` into the exact same `slug_curves` / `slug_bands` GPU buffers as text:

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconId {
    Segno, Coda, Vamp, Play, Pause, Stop,
    Speaker, SpeakerMuted, Pin, Flash, Loop,
    ChevronLeft, ChevronRight, ChevronUp, ChevronDown,
    ArrowRight, Warning, Diamond, Dot, Grid,
}
```

Icons render at any zoom level, arbitrary rotation angle `angle_rad`, and optional selective bloom weight `emissive` through one unified `DisplayList::icon(rect, icon, color, angle_rad, emissive)` call with zero texture atlases or bitmap scaling artifacts.

---

## 5. Unified `DisplayList` & Single-Pass Painter's Order (`crates/gui/src/display.rs`)

### 5.1 `GlyphInstance` (`64 B` Exact, 16-Byte Aligned)

```rust
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct GlyphInstance {
    pub origin: [f32; 2],   // Baseline-left origin in physical pixels
    pub axis_x: [f32; 2],   // +1.0 em X vector: [px_per_em * cos(theta),  px_per_em * sin(theta)]
    pub axis_y: [f32; 2],   // +1.0 em Y vector: [px_per_em * sin(theta), -px_per_em * cos(theta)]
    pub em_rect: [f32; 4],  // Tight glyph bounds [min_x, min_y, max_x, max_y] in em-space
    pub color: [f32; 4],    // Linear RGBA color (Color::to_linear())
    pub band_loc: [u32; 2], // [band_offset, band_count] in slug_bands
    pub emissive: f32,      // Selective bloom weight (0.0 = crisp UI, > 0.0 = glowing badge)
    pub _pad: f32,
}
```

Instance vertex attributes (`wgpu::VertexStepMode::Instance`, stride `64 B`):
`0 => Float32x2 (origin)`, `1 => Float32x2 (axis_x)`, `2 => Float32x2 (axis_y)`, `3 => Float32x4 (em_rect)`, `4 => Float32x4 (color)`, `5 => Uint32x2 (band_loc)`, `6 => Float32x2 ([emissive, _pad])`.

### 5.2 True Painter's-Order Interleaving & Scoped Clipping
- **Unified `DrawCmd`:** Each `DisplayLayer` (`Base`, `BaseFloat`, `Overlay`) records coalesced batches into one ordered `commands: Vec<DrawCmd>`:
  ```rust
  pub enum DrawCmd {
      Quads(DrawBatch),
      Curves(DrawBatch),
      Glyphs(DrawBatch),
  }
  ```
- **Single-pass pipeline switching:** `LayerBuffers::draw` tracks `ActivePipeline::{None, Quads, Curves, Glyphs}` and switches cleanly between `quad_pipeline` (`sdf_quad.wgsl`), `scope_pipeline` (`scope.wgsl`), and `slug_pipeline` (`slug.wgsl`) while sharing one `last_scissor` state. Text on a background Starfield card is occluded identically and atomically by any foreground card, radial petal, or sheet drawn after it.
- **Scoped clipping (`DisplayList::with_clip`):** `push_clip` and `pop_clip` remain private; every clipped widget scopes its scissor rect via `dl.with_clip(rect, |dl| ...)`, asserting `clip_depth() == 1` at layer boundaries and frame end.
- **Logical-to-Physical DPI Scaling:** `origin`, `axis_x`, and `axis_y` scale by the surface DPI factor identically to `QuadInstance` and scissor clips.
- **Recording API:**
  - `dl.text(rect, text, size, bold, color, align)` — fast axis-aligned monospace layout snapping baseline `origin[1]` to integer physical pixels (`round()`) for razor-sharp `1×` DPI horizontal stems.
  - `dl.text_transformed(anchor, text, size, bold, color, align, angle_rad, emissive)` — arbitrary rotation, continuous zoom scale, and selective bloom for `Conductor Orbit` rings, radial spokes, and Bezier wire pills.
  - `dl.icon(rect, icon, color, angle_rad, emissive)` — emits one pre-compiled `IconId` `GlyphInstance`.

---

## 6. Hardened `slug.wgsl` Analytic Shader & Bloom Pipeline (`crates/gui/src/gpu/`)

### 6.1 Vertex Expansion & Hardware-Derivative Footprint
- `vs_main` expands each instanced 6-vertex quad by `DILATION_PX = 0.75` physical pixels converted to em-space (`pad_em = vec2(DILATION_PX / len_x, DILATION_PX / len_y)`) so antialiased fringes never clip against tight glyph bounding boxes at any scale or rotation.
- In the fragment shader, `dpdx(in.em_pos)` and `dpdy(in.em_pos)` compute exact rotation- and zoom-aware `pixels_per_em = vec2(1.0 / max(hypot(em_dx.x, em_dy.x), 1e-5), 1.0 / max(hypot(em_dx.y, em_dy.y), 1e-5))`.

### 6.2 NaN/Inf-Safe Root Solvers (`solve_horiz_poly` & `solve_vert_poly`)
Straight contour segments promoted to midpoint quadratics have $a = p_0 - 2 p_1 + p_2 = 0$. To guarantee zero `1.0 / 0.0` `Inf` or `0.0 * Inf = NaN` hazards on Metal, Vulkan, DX12, and WebGPU:
- `solve_horiz_poly` branches on `abs(a.y) < 1e-5`:
  - **Linear branch (`abs(a.y) < 1e-5`):** Guards `abs(b.y) < 1e-6` (returning `t = 0.0` when degenerate), otherwise solves `t1 = t2 = p01.y * (0.5 / b.y)`.
  - **Quadratic branch (`else`):** Computes `ra = 1.0 / a.y` strictly inside the `else` branch, clamps discriminant `d = sqrt(max(b.y * b.y - a.y * p01.y, 0.0))`, and solves `t1 = (b.y - d) * ra`, `t2 = (b.y + d) * ra`.
- `solve_vert_poly` applies the exact symmetric guards on `a.x` and `b.x`.

### 6.3 Exact Lengyel Weighted-Average `CalcCoverage`
Both horizontal (`+X`) and vertical (`+Y`) band loops evaluate `calc_root_code` and accumulate signed ray winding (`x_cov`, `y_cov`) with early loop exit whenever `max(p0, p1, p2) * pixels_per_em < -0.5`. Alongside coverage, each active root updates its axis proximity weight (`x_wgt`, `y_wgt`):

```wgsl
// Horizontal active root r.x / r.y:
x_wgt = max(x_wgt, clamp(1.0 - abs(r_val) * 2.0, 0.0, 1.0));
// Vertical active root r.x / r.y:
y_wgt = max(y_wgt, clamp(1.0 - abs(r_val) * 2.0, 0.0, 1.0));

// Lengyel weighted-average combination:
let raw_cov = clamp(
    max(
        abs(x_cov * x_wgt + y_cov * y_wgt) / max(x_wgt + y_wgt, 1.0 / 65536.0),
        min(abs(x_cov), abs(y_cov)),
    ),
    0.0,
    1.0,
);
```

This weighted combination yields exact sub-pixel antialiasing on both edges of axis-aligned vertical and horizontal monospace stems while preserving crisp interior fill and compound holes (`'0'`, `'8'`, `'B'`, `'@'`, `IconId::Coda`).

### 6.4 Luminance-Adaptive Linear Stem Gamma
Because `wgpu` blends in linear RGB, small glyphs (`px_per_em < 16.0`) exhibit opposite perceived optical weight for bright-on-dark vs. dark-on-light text. `eval_slug_coverage` computes linear glyph luminance `luma = dot(in.color.rgb, vec3(0.2126, 0.7152, 0.0722))` and interpolates a small-size stem gamma smoothly across `small_t = clamp((16.0 - px_per_em) / 8.0, 0.0, 1.0)`:
- Bright-on-dark text (`CadenceDark`, `MidnightNeon`): subtle thickening (`gamma ≈ 0.84`) preventing washed-out thin stems.
- Dark-on-light text (`StudioLight`): subtle lightening (`gamma ≈ 1.04`) preventing over-bold dark ink bloom.
- Large display text (`px_per_em >= 16.0`): exact linear coverage (`gamma = 1.0`).

### 6.5 Dual Fragment Entry Points & 4-Shader GPU Pass Architecture
`GpuRenderer` executes strictly lightweight pipelines with zero full-resolution offscreen render targets:
1. **Half-Resolution Selective Emissive + Separable Bloom (`bloom.wgsl`, `BLOOM_FORMAT = Rgba8Unorm`):** Renders emissive `sdf_quad`, `scope`, and `slug` (`fs_emissive`, premultiplied Porter-Duff `OVER` scaling linear emissive `[0.0, 2.0]` by `EMISSIVE_ENCODE_SCALE = 0.5`) into a half-resolution target followed by a 2-pass separable Gaussian blur controlled by `theme.glow.bloom_strength`.
2. **Direct Single-Pass Swapchain Geometry (`sdf_quad.wgsl`, `scope.wgsl`, `slug.wgsl::fs_main`):** Renders `Base` and `BaseFloat` layers in exact `DisplayList` painter's order (`fs_main` emits straight linear `vec4(in.color.rgb, in.color.a * cov)` under `ALPHA_BLENDING`, discarding `cov <= 0.002`).
3. **Hardware-Additive Bloom Composite + Bloom-Free `Overlay`:** Composites half-res bloom additively, then renders the `Overlay` layer (`Radial`, `Sheet`, `Confirm`) crisp and bloom-free on top.

---

## 7. Co-Emitted Immediate-Mode `HitMap` (`crates/gui/src/hit.rs`)

To guarantee zero coordinate drift between GPU rendering and mouse/trackpad interaction across continuous `Map` zoom, dynamic `UI Scale`, Corner Moons, Radials, Bezier wires, and 2D Option A Lens handles, hit regions are emitted inline alongside `DisplayList` draw calls:

```rust
pub enum HitLayer {
    Base,
    BaseFloat,
    Overlay,
}

pub enum HitShape {
    Rect(Rect),
    Circle { center: [f32; 2], radius: f32 },
    AnnulusArc { center: [f32; 2], inner_r: f32, outer_r: f32, start_rad: f32, end_rad: f32 },
    QuadBezier { p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], half_tol: f32 },
}
```

- **Automatic Scissor Clipping:** Calling `dl.push_hit(target, shape)` captures the active `HitLayer` and intersects the region with `dl.current_clip()` automatically, so scrolled/clipped rows or cards never intercept pointer clicks outside their visible viewport.
- **Deterministic Z-Order Hit Testing:** `HitMap::hit_test(x, y)` scans layers in reverse painter order (`Overlay -> BaseFloat -> Base`) and within each layer from last-emitted to first-emitted, matching the exact z-order precedence `Confirm > Radial > Sheet > Corner Moons & Ribbon > Active Lens > Starfield Cards & Ports > Bezier Wires (half_tol <= 9 px) > Empty Sky`.

---

## 8. Mandatory Verification Invariants (`cargo test -p cadence-gui`)

1. **Exact Monospace Metrics & Zero Ligatures:** Regular (`400`) and Bold (`700`) report identical `advance_em` via `skrifa`; `"-/="`, `"->"`, and `"</>"` emit literal separate glyph runs; every Cadence UI symbol and `IconId` compiles to non-empty valid curves.
2. **Band Sorting, Seam Padding & Winding Coverage:** Horizontal bands sort descending by `max_x`; vertical bands sort descending by `max_y`; compound-hole glyphs (`'0'`, `'8'`, `'B'`, `'@'`, `IconId::Coda`) evaluate interior coverage `>= 0.98` and exterior coverage `0.0`; both outer edges of horizontal and vertical monospace stems evaluate smooth fractional AA coverage.
3. **Headless Offscreen GPU Suite:** Offscreen `wgpu` captures verify:
   - True painter's-order occlusion (opaque foreground `Card B` completely occludes background `Card A` text).
   - Smooth antialiased coverage on rotated (`35°`) labels and continuous zoom (`0.45×` to `1.75×`).
   - Zero GPU buffer reallocations or allocations across 600 simulated continuous-zoom frames.
   - Legible dual-theme rendering in both `CadenceDark` and `StudioLight` at `1×` and `2×` DPI.
