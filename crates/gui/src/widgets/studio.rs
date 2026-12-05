//! Reusable studio DSP meter & oscilloscope widget primitives composed across
//! lenses, chrome bars, and sheets:
//! - [`StereoMeter`]: vertical/horizontal stereo level meter using ONE authoritative dB scale
//! - [`GrMeter`]: gain-reduction meter + peak-hold tick for Compressor, Limiter, and Soundstage
//! - [`Oscilloscope`]: silence-floored (`< 1e-4`) waveform scope with optional rising zero-crossing trigger lock

use crate::display::{DisplayList, Rect};
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{draw_meter_bar, MeterBarSpec};

/// Default silence threshold below which [`Oscilloscope`] renders a calm center baseline.
pub const DEFAULT_SCOPE_SILENCE_FLOOR: f32 = 1e-4;

/// Orientation selector shared by [`StereoMeter`] and [`GrMeter`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MeterOrientation {
    /// Horizontal when `rect.w >= rect.h`, vertical otherwise.
    #[default]
    Auto,
    Horizontal,
    Vertical,
}

impl MeterOrientation {
    #[inline]
    fn is_horizontal(self, rect: Rect) -> bool {
        match self {
            Self::Auto => rect.w >= rect.h,
            Self::Horizontal => true,
            Self::Vertical => false,
        }
    }
}

/// Vertical or horizontal stereo level meter composing [`draw_meter_bar`] over pre-normalized
/// `[0.0, 1.0]` levels so every surface shares ONE authoritative threshold scale, peak-hold tick,
/// hot `> 0 dBFS` amber state, and red digital clip latch.
#[derive(Clone, Copy, Debug)]
pub struct StereoMeter {
    pub level_norm: [f32; 2],
    pub hold_norm: [f32; 2],
    pub hot: bool,
    pub clipped: bool,
    pub orientation: MeterOrientation,
    pub channel_gap: f32,
}

impl StereoMeter {
    pub const fn new(level_norm: [f32; 2], hold_norm: [f32; 2]) -> Self {
        Self {
            level_norm,
            hold_norm,
            hot: false,
            clipped: false,
            orientation: MeterOrientation::Auto,
            channel_gap: 3.0,
        }
    }

    pub const fn hot(mut self, hot: bool) -> Self {
        self.hot = hot;
        self
    }

    pub const fn clipped(mut self, clipped: bool) -> Self {
        self.clipped = clipped;
        self
    }

    pub const fn orientation(mut self, orientation: MeterOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    pub const fn channel_gap(mut self, gap_px: f32) -> Self {
        self.channel_gap = gap_px;
        self
    }

    pub fn draw(&self, dl: &mut DisplayList, rect: Rect, theme: &Theme) {
        if rect.is_empty() {
            return;
        }
        let gap = self.channel_gap.max(0.0);
        let (left_rect, right_rect) = if self.orientation.is_horizontal(rect) {
            let bar_h = ((rect.h - gap) * 0.5).max(1.0);
            (
                Rect::new(rect.x, rect.y, rect.w, bar_h),
                Rect::new(rect.x, rect.y + bar_h + gap, rect.w, bar_h),
            )
        } else {
            let bar_w = ((rect.w - gap) * 0.5).max(1.0);
            (
                Rect::new(rect.x, rect.y, bar_w, rect.h),
                Rect::new(rect.x + bar_w + gap, rect.y, bar_w, rect.h),
            )
        };

        draw_meter_bar(
            dl,
            left_rect,
            MeterBarSpec {
                level_norm: self.level_norm[0],
                hold_norm: self.hold_norm[0],
                hot: self.hot,
                clipped: self.clipped,
            },
            theme,
        );
        draw_meter_bar(
            dl,
            right_rect,
            MeterBarSpec {
                level_norm: self.level_norm[1],
                hold_norm: self.hold_norm[1],
                hot: self.hot,
                clipped: self.clipped,
            },
            theme,
        );
    }
}

/// Dynamics gain-reduction meter (`0..max_db`, default `24 dB`) with peak-hold tick.
///
/// Vertical meters descend from top (`0 dB` at top); horizontal meters extend right-to-left
/// from `0 dB` at the right edge.
#[derive(Clone, Copy, Debug)]
pub struct GrMeter {
    pub gr_db: f32,
    pub gr_hold_db: f32,
    pub max_db: f32,
    pub orientation: MeterOrientation,
}

impl GrMeter {
    pub const fn new(gr_db: f32, gr_hold_db: f32) -> Self {
        Self {
            gr_db,
            gr_hold_db,
            max_db: 24.0,
            orientation: MeterOrientation::Auto,
        }
    }

    pub const fn max_db(mut self, max_db: f32) -> Self {
        self.max_db = max_db;
        self
    }

    pub const fn orientation(mut self, orientation: MeterOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    pub fn draw(&self, dl: &mut DisplayList, rect: Rect, theme: &Theme) {
        if rect.is_empty() {
            return;
        }
        let radius = (rect.w.min(rect.h) * 0.30).clamp(1.5, 3.0);
        dl.panel(
            rect,
            theme.meter.track_bg,
            theme.border.subtle,
            radius,
            1.0,
            0.0,
        );
        let inner = rect.inset(1.0, 1.0);
        if inner.is_empty() {
            return;
        }

        let max_db = if self.max_db.is_finite() && self.max_db > 1e-3 {
            self.max_db
        } else {
            24.0
        };
        let gr = if self.gr_db.is_finite() {
            self.gr_db.max(0.0)
        } else {
            0.0
        };
        let hold = if self.gr_hold_db.is_finite() {
            self.gr_hold_db.max(gr)
        } else {
            gr
        };
        let gr_norm = (gr / max_db).clamp(0.0, 1.0);
        let hold_norm = (hold / max_db).clamp(0.0, 1.0);
        let horizontal = self.orientation.is_horizontal(rect);

        if gr_norm > 0.01 {
            let bar = if horizontal {
                let w = inner.w * gr_norm;
                Rect::new(inner.right() - w, inner.y, w, inner.h)
            } else {
                Rect::new(inner.x, inner.y, inner.w, inner.h * gr_norm)
            };
            dl.rounded_glow(bar, theme.meter.gr, 1.5, theme.glow.override_bar * 0.4);
        }

        if hold_norm > 0.02 {
            let tick = if horizontal {
                let tx = (inner.right() - inner.w * hold_norm)
                    .clamp(inner.x, (inner.right() - 1.5).max(inner.x));
                Rect::new(tx, inner.y, 1.5, inner.h)
            } else {
                let ty = (inner.y + inner.h * hold_norm)
                    .clamp(inner.y, (inner.bottom() - 1.5).max(inner.y));
                Rect::new(inner.x, ty, inner.w, 1.5)
            };
            dl.fill(tick, theme.meter.hold_tick);
        }
    }
}

/// Find the first rising zero-crossing (`prev <= 0 && curr >= silence_floor`) within the first
/// half of `samples` so periodic waveforms lock steadily in [`Oscilloscope`]. Returns `0` if no
/// clean crossing is found.
pub fn find_rising_zero_crossing(samples: &[f32], silence_floor: f32) -> usize {
    if samples.len() < 4 {
        return 0;
    }
    let search_end = (samples.len() / 2).max(2).min(samples.len());
    let thresh = if silence_floor.is_finite() && silence_floor > 0.0 {
        silence_floor
    } else {
        DEFAULT_SCOPE_SILENCE_FLOOR
    };
    let mut prev = if samples[0].is_finite() {
        samples[0]
    } else {
        0.0
    };
    for (i, &raw) in samples.iter().enumerate().take(search_end).skip(1) {
        let curr = if raw.is_finite() { raw } else { 0.0 };
        if prev <= 0.0 && curr >= thresh {
            return i;
        }
        prev = curr;
    }
    0
}

/// Time-domain waveform oscilloscope with `< 1e-4` silence threshold (rendering a calm center
/// baseline instead of dead noise), optional rising zero-crossing trigger lock, and non-finite
/// sample sanitization.
#[derive(Clone, Copy, Debug)]
pub struct Oscilloscope<'a> {
    pub samples: &'a [f32],
    pub color: Color,
    pub stroke_width: f32,
    pub fill_alpha: Option<f32>,
    pub framed: bool,
    pub trigger_lock: bool,
    pub silence_floor: f32,
}

impl<'a> Oscilloscope<'a> {
    pub const fn new(samples: &'a [f32], color: Color) -> Self {
        Self {
            samples,
            color,
            stroke_width: 1.6,
            fill_alpha: None,
            framed: true,
            trigger_lock: true,
            silence_floor: DEFAULT_SCOPE_SILENCE_FLOOR,
        }
    }

    pub const fn stroke_width(mut self, width: f32) -> Self {
        self.stroke_width = width;
        self
    }

    pub const fn fill_alpha(mut self, alpha: Option<f32>) -> Self {
        self.fill_alpha = alpha;
        self
    }

    pub const fn framed(mut self, framed: bool) -> Self {
        self.framed = framed;
        self
    }

    pub const fn trigger_lock(mut self, lock: bool) -> Self {
        self.trigger_lock = lock;
        self
    }

    pub const fn silence_floor(mut self, floor: f32) -> Self {
        self.silence_floor = floor;
        self
    }

    pub fn draw(&self, dl: &mut DisplayList, rect: Rect, theme: &Theme) {
        if rect.is_empty() {
            return;
        }
        let inner = if self.framed {
            dl.panel(
                rect,
                theme.surface.recessed,
                theme.border.subtle,
                theme.radii.badge,
                1.0,
                0.0,
            );
            let inset = rect.inset(2.5, 2.0);
            if inset.is_empty() {
                return;
            }
            let mid_y = inset.y + inset.h * 0.5;
            dl.fill(
                Rect::new(inset.x, mid_y - 0.5, inset.w, 1.0),
                theme.grid_line(false),
            );
            inset
        } else {
            rect
        };

        let mid_y = inner.y + inner.h * 0.5;
        let floor = if self.silence_floor.is_finite() && self.silence_floor >= 0.0 {
            self.silence_floor
        } else {
            DEFAULT_SCOPE_SILENCE_FLOOR
        };

        // Check peak finite magnitude; below silence floor render a calm flat baseline.
        let peak_abs = self
            .samples
            .iter()
            .copied()
            .filter(|s| s.is_finite())
            .fold(0.0_f32, |acc, s| acc.max(s.abs()));

        if self.samples.len() < 2 || peak_abs < floor {
            dl.polyline(
                &[(inner.x, mid_y), (inner.right(), mid_y)],
                (self.stroke_width * 0.85).max(1.0),
                theme.dimmed(self.color, 0.55),
                0.0,
                None,
            );
            return;
        }

        let start = if self.trigger_lock {
            find_rising_zero_crossing(self.samples, floor)
        } else {
            0
        };
        let window = if self.samples.len().saturating_sub(start) >= 2 {
            &self.samples[start..]
        } else {
            self.samples
        };

        let step = (window.len() / 128).max(1);
        let half_h = inner.h * 0.46;
        let count = window.iter().step_by(step).count();
        if count < 2 {
            return;
        }
        let denom = (count - 1) as f32;
        let pts: Vec<(f32, f32)> = window
            .iter()
            .step_by(step)
            .enumerate()
            .map(|(i, &s)| {
                let xn = i as f32 / denom;
                let clamped = if s.is_finite() {
                    s.clamp(-1.0, 1.0)
                } else {
                    0.0
                };
                (inner.x + inner.w * xn, mid_y - clamped * half_h)
            })
            .collect();

        dl.polyline(
            &pts,
            self.stroke_width,
            self.color,
            theme.glow.scope * 0.85,
            self.fill_alpha.map(|a| (mid_y, a)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_meter_and_gr_meter_render_cleanly_in_both_orientations_and_themes() {
        for theme in [Theme::cadence_dark(), Theme::studio_light()] {
            let mut dl = DisplayList::new(400.0, 200.0, 1.0);
            // Horizontal stereo meter (normal + hot + clipped)
            StereoMeter::new([0.85, 1.08], [0.95, 1.15])
                .hot(true)
                .clipped(true)
                .orientation(MeterOrientation::Horizontal)
                .draw(&mut dl, Rect::new(10.0, 10.0, 120.0, 16.0), &theme);
            // Vertical stereo meter with NaN sanitization
            StereoMeter::new([f32::NAN, 0.5], [f32::INFINITY, 0.75])
                .orientation(MeterOrientation::Vertical)
                .draw(&mut dl, Rect::new(150.0, 10.0, 28.0, 120.0), &theme);
            // Vertical & Horizontal GR meters
            GrMeter::new(6.5, 9.2)
                .orientation(MeterOrientation::Vertical)
                .draw(&mut dl, Rect::new(190.0, 10.0, 10.0, 120.0), &theme);
            GrMeter::new(4.0, 7.0)
                .orientation(MeterOrientation::Horizontal)
                .draw(&mut dl, Rect::new(220.0, 10.0, 100.0, 10.0), &theme);

            assert_eq!(dl.clip_depth(), 1);
            assert!(!dl.base.quads.is_empty());
            for q in &dl.base.quads {
                assert!(q.rect.iter().all(|v| v.is_finite()));
            }
        }
    }

    #[test]
    fn oscilloscope_silence_floor_trigger_lock_and_nan_sanitization() {
        let theme = Theme::cadence_dark();
        let rect = Rect::new(10.0, 10.0, 200.0, 60.0);

        // 1. Sub-floor noise (< 1e-4) draws calm center baseline (2-point flat line = 6 stroke verts).
        let quiet = vec![5e-5_f32, -4e-5, 2e-5, -1e-5, 3e-5, 0.0];
        let mut dl = DisplayList::new(300.0, 100.0, 1.0);
        Oscilloscope::new(&quiet, theme.accent.playhead)
            .framed(false)
            .draw(&mut dl, rect, &theme);
        assert_eq!(dl.base.curve_vertices.len(), 6);
        let mid_y = rect.y + rect.h * 0.5;
        let avg_y: f32 = dl.base.curve_vertices.iter().map(|v| v.pos[1]).sum::<f32>() / 6.0;
        assert!((avg_y - mid_y).abs() < 1e-3);

        // 2. Rising zero-crossing trigger lock locates the positive crossing cleanly.
        let sine: Vec<f32> = (0..128)
            .map(|i| ((i as f32 / 32.0 + 0.35) * std::f32::consts::TAU).sin() * 0.8)
            .collect();
        let trig = find_rising_zero_crossing(&sine, DEFAULT_SCOPE_SILENCE_FLOOR);
        assert!(trig > 0 && trig < 64);
        assert!(sine[trig - 1] <= 0.0 && sine[trig] >= DEFAULT_SCOPE_SILENCE_FLOOR);

        // 3. Non-finite samples never produce NaN vertices.
        let dirty = vec![
            0.0,
            f32::NAN,
            0.5,
            f32::INFINITY,
            -0.5,
            f32::NEG_INFINITY,
            0.25,
        ];
        dl.clear();
        Oscilloscope::new(&dirty, theme.accent.audition).draw(&mut dl, rect, &theme);
        assert!(!dl.base.curve_vertices.is_empty());
        assert!(dl
            .base
            .curve_vertices
            .iter()
            .all(|v| v.pos[0].is_finite() && v.pos[1].is_finite()));
    }
}
