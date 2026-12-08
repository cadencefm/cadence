//! Application window icons and analytical `[0, 1] x [0, 1]` quadratic Bézier
//! warning-glyph contour synthesis compiled through the shared Slug outline pipeline.
//!
//! - Window / Dock icon: embeds the canonical 256×256 PNG derived from
//!   `assets/icons/cadence.svg` for `winit` and macOS `NSApplication`.
//! - Warning glyph fallback (`warning_unit_quads`): resolution-independent quadratic
//!   Bézier contour in Y-up `[0, 1] x [0, 1]` unit space compiled directly into the
//!   Slug curve/band GPU buffers when an embedded font face omits `'⚠'`.

use std::f32::consts::{PI, TAU};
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

/// Single quadratic Bézier contour segment in Y-up `[0, 1] x [0, 1]` unit space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnitQuad {
    pub p0: [f32; 2],
    pub p1: [f32; 2],
    pub p2: [f32; 2],
}

/// Generate analytical quadratic Bézier contours for the `'⚠'` warning glyph fallback
/// in Y-up `[0, 1] x [0, 1]` unit space (CW outer triangle + CCW exclamation holes).
pub fn warning_unit_quads() -> Vec<UnitQuad> {
    let mut b = ContourBuilder::new();
    b.polygon_cw(&[
        [0.50, 0.91],
        [0.92, 0.14],
        [0.88, 0.11],
        [0.12, 0.11],
        [0.08, 0.14],
    ]);
    b.rect_ccw(0.445, 0.38, 0.555, 0.68);
    b.circle_ccw(0.50, 0.245, 0.058);
    b.quads
}

struct ContourBuilder {
    quads: Vec<UnitQuad>,
    start: [f32; 2],
    curr: [f32; 2],
}

impl ContourBuilder {
    fn new() -> Self {
        Self {
            quads: Vec::with_capacity(20),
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

    fn polygon(&mut self, pts: &[[f32; 2]], want_cw: bool) {
        if pts.len() < 3 {
            return;
        }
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

    fn circle_ccw(&mut self, cx: f32, cy: f32, r: f32) {
        self.move_to([cx + r, cy]);
        self.arc_to(cx, cy, r, 0.0, TAU);
        self.close();
    }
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
    fn warning_glyph_produces_finite_unit_space_contours() {
        let quads = warning_unit_quads();
        assert!(
            !quads.is_empty(),
            "warning_unit_quads must emit non-empty quadratic Bézier contours"
        );
        for q in &quads {
            for pt in [q.p0, q.p1, q.p2] {
                assert!(
                    pt[0].is_finite() && pt[1].is_finite(),
                    "warning_unit_quads has non-finite control point {pt:?}"
                );
                assert!(
                    pt[0] >= -0.05 && pt[0] <= 1.05 && pt[1] >= -0.05 && pt[1] <= 1.05,
                    "warning_unit_quads control point {pt:?} escaped [0, 1] unit bounds"
                );
            }
        }
    }
}
