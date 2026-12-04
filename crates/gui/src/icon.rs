//! Application window icons and analytical `[0, 1] x [0, 1]` quadratic Bézier
//! vector micro-icons (`IconId`) compiled through the shared Slug outline pipeline.
//!
//! - Window / Dock icon: embeds the canonical 256×256 PNG derived from
//!   `assets/icons/cadence.svg` for `winit` and macOS `NSApplication`.
//! - UI & musical micro-icons (`IconId`): resolution-independent quadratic Bézier
//!   contours in Y-up `[0, 1] x [0, 1]` unit space compiled directly into the
//!   Slug curve/band GPU buffers alongside font outlines.

use std::f32::consts::{FRAC_PI_2, PI, TAU};
use winit::window::{Icon, WindowAttributes};

/// Embedded 256×256 PNG application icon (derived from `assets/icons/cadence.svg`).
pub const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/icons/cadence-256.png");

/// Decode the embedded PNG icon into a `winit::window::Icon`.
pub fn load_window_icon() -> Option<Icon> {
    let img = image::load_from_memory_with_format(APP_ICON_PNG, image::ImageFormat::Png).ok()?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Icon::from_rgba(rgba.into_raw(), w, h).ok()
}

/// Attach the Cadence window icon (and Windows taskbar icon) to `WindowAttributes`.
pub fn apply_window_icon(mut attrs: WindowAttributes) -> WindowAttributes {
    if let Some(icon) = load_window_icon() {
        #[cfg(target_os = "windows")]
        {
            use winit::platform::windows::WindowAttributesExtWindows;
            attrs = attrs.with_taskbar_icon(Some(icon.clone()));
        }
        attrs = attrs.with_window_icon(Some(icon));
    }
    attrs
}

/// Install the macOS Dock / Cmd-Tab application icon on the main thread.
///
/// No-op on non-macOS platforms (where [`apply_window_icon`] supplies the icon).
pub fn install_app_icon() {
    #[cfg(target_os = "macos")]
    {
        use objc2::ClassType;
        use objc2_app_kit::{NSApplication, NSImage};
        use objc2_foundation::{MainThreadMarker, NSData};

        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let data = NSData::with_bytes(APP_ICON_PNG);
        if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
            let app = NSApplication::sharedApplication(mtm);
            // SAFETY: Called on the main thread via `MainThreadMarker` with a valid retained `NSImage`.
            unsafe {
                app.setApplicationIconImage(Some(&image));
            }
        }
    }
}

/// Resolution-independent vector micro-icons compiled into the shared Slug GPU buffers.
#[repr(usize)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconId {
    Segno = 0,
    Coda = 1,
    Vamp = 2,
    Play = 3,
    Pause = 4,
    Stop = 5,
    Speaker = 6,
    SpeakerMuted = 7,
    Pin = 8,
    Flash = 9,
    Loop = 10,
    ChevronLeft = 11,
    ChevronRight = 12,
    ChevronUp = 13,
    ChevronDown = 14,
    ArrowRight = 15,
    Warning = 16,
    Diamond = 17,
    Dot = 18,
    Grid = 19,
}

impl IconId {
    /// Total number of compiled vector micro-icons.
    pub const COUNT: usize = 20;

    /// Canonical ordered list of all [`IconId`] variants.
    pub const ALL: [IconId; Self::COUNT] = [
        IconId::Segno,
        IconId::Coda,
        IconId::Vamp,
        IconId::Play,
        IconId::Pause,
        IconId::Stop,
        IconId::Speaker,
        IconId::SpeakerMuted,
        IconId::Pin,
        IconId::Flash,
        IconId::Loop,
        IconId::ChevronLeft,
        IconId::ChevronRight,
        IconId::ChevronUp,
        IconId::ChevronDown,
        IconId::ArrowRight,
        IconId::Warning,
        IconId::Diamond,
        IconId::Dot,
        IconId::Grid,
    ];

    /// Dense array index matching [`Self::ALL`].
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// Single quadratic Bézier contour segment in Y-up `[0, 1] x [0, 1]` unit icon space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnitQuad {
    pub p0: [f32; 2],
    pub p1: [f32; 2],
    pub p2: [f32; 2],
}

/// Generate analytical quadratic Bézier contours for `icon` in Y-up `[0, 1] x [0, 1]` space.
///
/// Solid outer contours use clockwise (CW) winding and carved holes use counter-clockwise
/// (CCW) winding, matching TrueType non-zero winding conventions.
pub fn icon_unit_quads(icon: IconId) -> Vec<UnitQuad> {
    let mut b = IconContourBuilder::new();
    match icon {
        IconId::Segno => build_segno(&mut b),
        IconId::Coda => build_coda(&mut b),
        IconId::Vamp => build_vamp(&mut b),
        IconId::Play => build_play(&mut b),
        IconId::Pause => build_pause(&mut b),
        IconId::Stop => build_stop(&mut b),
        IconId::Speaker => build_speaker(&mut b),
        IconId::SpeakerMuted => build_speaker_muted(&mut b),
        IconId::Pin => build_pin(&mut b),
        IconId::Flash => build_flash(&mut b),
        IconId::Loop => build_loop(&mut b),
        IconId::ChevronLeft => build_chevron(&mut b, PI),
        IconId::ChevronRight => build_chevron(&mut b, 0.0),
        IconId::ChevronUp => build_chevron(&mut b, FRAC_PI_2),
        IconId::ChevronDown => build_chevron(&mut b, -FRAC_PI_2),
        IconId::ArrowRight => build_arrow_right(&mut b),
        IconId::Warning => build_warning(&mut b),
        IconId::Diamond => build_diamond(&mut b),
        IconId::Dot => b.circle_cw(0.5, 0.5, 0.34),
        IconId::Grid => build_grid(&mut b),
    }
    b.quads
}

struct IconContourBuilder {
    quads: Vec<UnitQuad>,
    start: [f32; 2],
    curr: [f32; 2],
}

impl IconContourBuilder {
    fn new() -> Self {
        Self {
            quads: Vec::with_capacity(32),
            start: [0.0, 0.0],
            curr: [0.0, 0.0],
        }
    }

    fn move_to(&mut self, p: [f32; 2]) {
        self.start = p;
        self.curr = p;
    }

    fn line_to(&mut self, p2: [f32; 2]) {
        let p0 = self.curr;
        let dx = p2[0] - p0[0];
        let dy = p2[1] - p0[1];
        if dx * dx + dy * dy > 1e-10 {
            let p1 = [0.5 * (p0[0] + p2[0]), 0.5 * (p0[1] + p2[1])];
            self.quads.push(UnitQuad { p0, p1, p2 });
            self.curr = p2;
        }
    }

    fn quad_to(&mut self, p1: [f32; 2], p2: [f32; 2]) {
        let p0 = self.curr;
        let dx = p2[0] - p0[0];
        let dy = p2[1] - p0[1];
        if dx * dx + dy * dy > 1e-10 {
            self.quads.push(UnitQuad { p0, p1, p2 });
            self.curr = p2;
        }
    }

    fn close(&mut self) {
        self.line_to(self.start);
    }

    /// Push a closed polygon with guaranteed CW (`want_cw = true`) or CCW (`want_cw = false`) winding.
    fn polygon(&mut self, pts: &[[f32; 2]], want_cw: bool) {
        if pts.len() < 3 {
            return;
        }
        // Signed area in Y-up: positive = CCW, negative = CW.
        let mut area2 = 0.0_f32;
        for i in 0..pts.len() {
            let a = pts[i];
            let b = pts[(i + 1) % pts.len()];
            area2 += a[0] * b[1] - b[0] * a[1];
        }
        let is_cw = area2 < 0.0;
        if is_cw == want_cw {
            self.move_to(pts[0]);
            for &p in &pts[1..] {
                self.line_to(p);
            }
            self.close();
        } else {
            self.move_to(pts[pts.len() - 1]);
            for &p in pts[..pts.len() - 1].iter().rev() {
                self.line_to(p);
            }
            self.close();
        }
    }

    fn polygon_cw(&mut self, pts: &[[f32; 2]]) {
        self.polygon(pts, true);
    }

    fn rect_ccw(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) {
        self.polygon(&[[x0, y0], [x1, y0], [x1, y1], [x0, y1]], false);
    }

    /// Trace an open circular arc from `a0` to `a1` using quadratic Bézier segments.
    fn arc_to(&mut self, cx: f32, cy: f32, r: f32, a0: f32, a1: f32) {
        let sweep = a1 - a0;
        let segs = ((sweep.abs() / (PI * 0.25)).ceil() as usize).max(1);
        let step = sweep / segs as f32;
        let ctrl_r = r / (step * 0.5).cos();
        for i in 0..segs {
            let t0 = a0 + step * i as f32;
            let t1 = t0 + step;
            let tm = 0.5 * (t0 + t1);
            let p1 = [cx + ctrl_r * tm.cos(), cy + ctrl_r * tm.sin()];
            let p2 = [cx + r * t1.cos(), cy + r * t1.sin()];
            self.quad_to(p1, p2);
        }
    }

    fn circle_cw(&mut self, cx: f32, cy: f32, r: f32) {
        self.move_to([cx + r, cy]);
        self.arc_to(cx, cy, r, 0.0, -TAU);
        self.close();
    }

    fn circle_ccw(&mut self, cx: f32, cy: f32, r: f32) {
        self.move_to([cx + r, cy]);
        self.arc_to(cx, cy, r, 0.0, TAU);
        self.close();
    }

    fn ellipse_ring(&mut self, cx: f32, cy: f32, rx_out: f32, ry_out: f32, rx_in: f32, ry_in: f32) {
        self.ellipse_contour(cx, cy, rx_out, ry_out, true);
        self.ellipse_contour(cx, cy, rx_in, ry_in, false);
    }

    fn ellipse_contour(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, cw: bool) {
        let segs = 8usize;
        let step = if cw { -TAU } else { TAU } / segs as f32;
        let inv_cos = 1.0 / (step * 0.5).cos();
        self.move_to([cx + rx, cy]);
        for i in 0..segs {
            let t0 = step * i as f32;
            let t1 = t0 + step;
            let tm = 0.5 * (t0 + t1);
            let p1 = [cx + rx * inv_cos * tm.cos(), cy + ry * inv_cos * tm.sin()];
            let p2 = [cx + rx * t1.cos(), cy + ry * t1.sin()];
            self.quad_to(p1, p2);
        }
        self.close();
    }

    fn rounded_rect_cw(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) {
        let r = r.clamp(0.0, 0.5 * (x1 - x0).min(y1 - y0));
        if r <= 1e-4 {
            self.polygon_cw(&[[x0, y0], [x0, y1], [x1, y1], [x1, y0]]);
            return;
        }
        // Start top-left after corner arc, walk CW in Y-up.
        self.move_to([x0 + r, y1]);
        self.line_to([x1 - r, y1]);
        self.quad_to([x1, y1], [x1, y1 - r]);
        self.line_to([x1, y0 + r]);
        self.quad_to([x1, y0], [x1 - r, y0]);
        self.line_to([x0 + r, y0]);
        self.quad_to([x0, y0], [x0, y0 + r]);
        self.line_to([x0, y1 - r]);
        self.quad_to([x0, y1], [x0 + r, y1]);
        self.close();
    }

    /// Solid CW rounded capsule stroke between `p0` and `p1` with half-width `half_w`.
    fn capsule_cw(&mut self, p0: [f32; 2], p1: [f32; 2], half_w: f32) {
        let dx = p1[0] - p0[0];
        let dy = p1[1] - p0[1];
        let len = dx.hypot(dy);
        if len < 1e-5 {
            self.circle_cw(p0[0], p0[1], half_w);
            return;
        }
        let ang = dy.atan2(dx);
        let nx = -dy / len * half_w;
        let ny = dx / len * half_w;
        self.move_to([p0[0] + nx, p0[1] + ny]);
        self.line_to([p1[0] + nx, p1[1] + ny]);
        self.arc_to(p1[0], p1[1], half_w, ang + FRAC_PI_2, ang - FRAC_PI_2);
        self.line_to([p0[0] - nx, p0[1] - ny]);
        self.arc_to(p0[0], p0[1], half_w, ang - FRAC_PI_2, ang - 3.0 * FRAC_PI_2);
        self.close();
    }

    /// Solid CW circular arc stroke centered at `(cx, cy)` with radius `r`,
    /// sweeping from `start_rad` to `end_rad` (`end_rad > start_rad`) with rounded caps.
    fn arc_stroke_cw(
        &mut self,
        cx: f32,
        cy: f32,
        r: f32,
        start_rad: f32,
        end_rad: f32,
        half_w: f32,
    ) {
        let r_out = r + half_w;
        let r_in = (r - half_w).max(0.01);
        let (a0, a1) = if end_rad >= start_rad {
            (start_rad, end_rad)
        } else {
            (end_rad, start_rad)
        };
        let cap0 = [cx + r * a0.cos(), cy + r * a0.sin()];
        let cap1 = [cx + r * a1.cos(), cy + r * a1.sin()];

        // Outer arc CW (a1 -> a0), rounded cap at a0, inner arc CCW (a0 -> a1), rounded cap at a1.
        self.move_to([cx + r_out * a1.cos(), cy + r_out * a1.sin()]);
        self.arc_to(cx, cy, r_out, a1, a0);
        self.arc_to(cap0[0], cap0[1], half_w, a0, a0 - PI);
        self.arc_to(cx, cy, r_in, a0, a1);
        self.arc_to(cap1[0], cap1[1], half_w, a1 + PI, a1);
        self.close();
    }
    /// Symmetric CW arrowhead anchored on a circle of radius `r` at angle `ang`, pointing
    /// clockwise (`cw = true`) or counter-clockwise (`cw = false`) along the circle tangent.
    fn arc_arrowhead_cw(&mut self, cx: f32, cy: f32, r: f32, ang: f32, cw: bool, size: f32) {
        let nx = ang.cos();
        let ny = ang.sin();
        let (tx, ty) = if cw { (ny, -nx) } else { (-ny, nx) };
        let px = cx + r * nx;
        let py = cy + r * ny;
        let tip = [px + tx * (size * 1.15), py + ty * (size * 1.15)];
        let back_x = px - tx * (size * 0.45);
        let back_y = py - ty * (size * 0.45);
        let outer = [back_x + nx * size, back_y + ny * size];
        let inner = [back_x - nx * size, back_y - ny * size];
        self.polygon_cw(&[tip, outer, inner]);
    }
}

fn build_segno(b: &mut IconContourBuilder) {
    // Classic musical Segno: smooth S-curve (upper-left & lower-right bellies) + diagonal slash + 2 dots.
    b.arc_stroke_cw(0.50, 0.67, 0.17, 0.25, 1.5 * PI, 0.058);
    b.arc_stroke_cw(0.50, 0.33, 0.17, -PI + 0.25, FRAC_PI_2, 0.058);
    b.capsule_cw([0.19, 0.16], [0.81, 0.84], 0.044);
    b.circle_cw(0.22, 0.56, 0.062);
    b.circle_cw(0.78, 0.44, 0.062);
}

fn build_coda(b: &mut IconContourBuilder) {
    // Classic musical Coda: oval ring (with CCW interior hole) + extending vertical & horizontal bars.
    b.ellipse_ring(0.50, 0.50, 0.30, 0.35, 0.17, 0.22);
    b.capsule_cw([0.50, 0.06], [0.50, 0.94], 0.052);
    b.capsule_cw([0.08, 0.50], [0.92, 0.50], 0.052);
}

fn build_vamp(b: &mut IconContourBuilder) {
    // Two opposing separated curved arrows forming a crisp repeat-vamp cycle.
    let r = 0.31;
    let hw = 0.062;
    b.arc_stroke_cw(0.50, 0.50, r, 0.55, PI - 0.32, hw);
    b.arc_arrowhead_cw(0.50, 0.50, r, 0.55, true, 0.145);

    b.arc_stroke_cw(0.50, 0.50, r, PI + 0.55, TAU - 0.32, hw);
    b.arc_arrowhead_cw(0.50, 0.50, r, PI + 0.55, true, 0.145);
}

fn build_play(b: &mut IconContourBuilder) {
    b.polygon_cw(&[[0.24, 0.14], [0.24, 0.86], [0.86, 0.50]]);
}

fn build_pause(b: &mut IconContourBuilder) {
    b.rounded_rect_cw(0.20, 0.14, 0.41, 0.86, 0.055);
    b.rounded_rect_cw(0.59, 0.14, 0.80, 0.86, 0.055);
}

fn build_stop(b: &mut IconContourBuilder) {
    b.rounded_rect_cw(0.18, 0.18, 0.82, 0.82, 0.08);
}

fn build_speaker_body(b: &mut IconContourBuilder) {
    b.polygon_cw(&[
        [0.12, 0.36],
        [0.12, 0.64],
        [0.29, 0.64],
        [0.50, 0.84],
        [0.54, 0.84],
        [0.54, 0.16],
        [0.50, 0.16],
        [0.29, 0.36],
    ]);
}

fn build_speaker(b: &mut IconContourBuilder) {
    build_speaker_body(b);
    b.arc_stroke_cw(0.52, 0.50, 0.19, -0.78, 0.78, 0.048);
    b.arc_stroke_cw(0.52, 0.50, 0.35, -0.82, 0.82, 0.048);
}

fn build_speaker_muted(b: &mut IconContourBuilder) {
    build_speaker_body(b);
    b.capsule_cw([0.64, 0.34], [0.90, 0.66], 0.052);
    b.capsule_cw([0.64, 0.66], [0.90, 0.34], 0.052);
}

fn build_pin(b: &mut IconContourBuilder) {
    // Upright thumbtack / pin silhouette: cap, tapered neck, collar, and needle.
    b.rounded_rect_cw(0.28, 0.78, 0.72, 0.92, 0.05);
    b.polygon_cw(&[
        [0.37, 0.78],
        [0.63, 0.78],
        [0.61, 0.54],
        [0.74, 0.44],
        [0.74, 0.38],
        [0.26, 0.38],
        [0.26, 0.44],
        [0.39, 0.54],
    ]);
    b.polygon_cw(&[[0.44, 0.38], [0.56, 0.38], [0.50, 0.08]]);
}

fn build_flash(b: &mut IconContourBuilder) {
    b.polygon_cw(&[
        [0.56, 0.94],
        [0.20, 0.46],
        [0.48, 0.46],
        [0.42, 0.06],
        [0.80, 0.54],
        [0.52, 0.54],
    ]);
}

fn build_loop(b: &mut IconContourBuilder) {
    // 265-degree circular arrow ending near top-right with crisp tangent-aligned CW arrowhead.
    let r = 0.30;
    b.arc_stroke_cw(0.50, 0.50, r, 0.68, TAU - 0.32, 0.066);
    b.arc_arrowhead_cw(0.50, 0.50, r, 0.68, true, 0.155);
}

fn build_chevron(b: &mut IconContourBuilder, dir_rad: f32) {
    let cos_a = dir_rad.cos();
    let sin_a = dir_rad.sin();
    let rot = |x: f32, y: f32| -> [f32; 2] {
        let dx = x - 0.5;
        let dy = y - 0.5;
        [0.5 + dx * cos_a - dy * sin_a, 0.5 + dx * sin_a + dy * cos_a]
    };
    let a = rot(0.34, 0.80);
    let apex = rot(0.68, 0.50);
    let c = rot(0.34, 0.20);
    b.capsule_cw(a, apex, 0.075);
    b.capsule_cw(apex, c, 0.075);
}

fn build_arrow_right(b: &mut IconContourBuilder) {
    b.capsule_cw([0.14, 0.50], [0.76, 0.50], 0.068);
    b.capsule_cw([0.52, 0.78], [0.82, 0.50], 0.068);
    b.capsule_cw([0.82, 0.50], [0.52, 0.22], 0.068);
}

fn build_warning(b: &mut IconContourBuilder) {
    // Solid warning triangle (CW) with carved exclamation mark (CCW holes).
    b.polygon_cw(&[
        [0.50, 0.91],
        [0.92, 0.14],
        [0.88, 0.11],
        [0.12, 0.11],
        [0.08, 0.14],
    ]);
    b.rect_ccw(0.445, 0.38, 0.555, 0.68);
    b.circle_ccw(0.50, 0.245, 0.058);
}

fn build_diamond(b: &mut IconContourBuilder) {
    b.polygon_cw(&[[0.50, 0.90], [0.88, 0.50], [0.50, 0.10], [0.12, 0.50]]);
}

fn build_grid(b: &mut IconContourBuilder) {
    let r = 0.055;
    b.rounded_rect_cw(0.14, 0.56, 0.44, 0.86, r);
    b.rounded_rect_cw(0.56, 0.56, 0.86, 0.86, r);
    b.rounded_rect_cw(0.14, 0.14, 0.44, 0.44, r);
    b.rounded_rect_cw(0.56, 0.14, 0.86, 0.44, r);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_app_icon_decodes_to_256x256_rgba() {
        let img = image::load_from_memory_with_format(APP_ICON_PNG, image::ImageFormat::Png)
            .expect("embedded cadence-256.png must decode cleanly");
        let rgba = img.to_rgba8();
        assert_eq!(rgba.dimensions(), (256, 256));
        assert!(
            rgba.pixels().any(|p| p.0[3] > 0),
            "app icon must contain visible non-transparent pixels"
        );
        assert!(
            load_window_icon().is_some(),
            "winit Icon::from_rgba must succeed for embedded app icon"
        );
    }

    #[test]
    fn all_vector_icons_produce_finite_unit_space_contours() {
        for (idx, icon) in IconId::ALL.into_iter().enumerate() {
            assert_eq!(icon.index(), idx);
            let quads = icon_unit_quads(icon);
            assert!(
                !quads.is_empty(),
                "IconId::{icon:?} must emit non-empty quadratic Bézier contours"
            );
            for q in &quads {
                for pt in [q.p0, q.p1, q.p2] {
                    assert!(
                        pt[0].is_finite() && pt[1].is_finite(),
                        "IconId::{icon:?} has non-finite control point {pt:?}"
                    );
                    assert!(
                        pt[0] >= -0.05 && pt[0] <= 1.05 && pt[1] >= -0.05 && pt[1] <= 1.05,
                        "IconId::{icon:?} control point {pt:?} escaped [0, 1] unit bounds"
                    );
                }
            }
        }
    }
}
