//! Reusable studio DSP & control widget primitives composed across drawers, visualizers,
//! chrome bars, and sheets:
//! - [`StereoMeter`]: vertical/horizontal stereo level meter using ONE authoritative dB scale
//! - [`GrMeter`]: gain-reduction meter + peak-hold tick for Compressor, Limiter, and ConsoleStrip
//! - [`Oscilloscope`]: silence-floored (`< 1e-4`) waveform scope with optional rising zero-crossing trigger lock
//! - [`ResponsePlot`]: analytical DSP curve canvas with grid, shaded fill, overlay curve, and handles
//! - [`ControlRow`]: unified tagged parameter/control row with bipolar tick and modulation indicator

use crate::display::{build_curve_pts, DisplayList, Rect, TextAlign};
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{
    draw_meter_bar, draw_mono_text, draw_norm_gauge, draw_pill, draw_safe_tag, measure_pill_width,
    truncate_mono_path, MeterBarSpec, NormGaugeSpec, PillStyle,
};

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

/// Interactive handle marker rendered on top of a [`ResponsePlot`].
#[derive(Clone, Debug)]
pub struct PlotHandle {
    pub x_norm: f32,
    pub y_norm: f32,
    pub selected: bool,
    pub label: Option<String>,
    pub color: Option<Color>,
}

/// Geometry returned by [`ResponsePlot::draw`] so callers can compose an overlay scope
/// inside `inner_plot` or anchor a Radial Halo at `focal_anchor`.
#[derive(Clone, Copy, Debug)]
pub struct ResponsePlotLayout {
    pub inner_plot: Rect,
    pub focal_anchor: [f32; 2],
}

/// Reusable analytical DSP curve canvas for EQ, Filter, Dynamics, Envelope, LFO, and Curve
/// visualizers with studio grid lines, shaded fill, crisp anti-aliased stroke, optional
/// reference/overlay curve, and interactive handle markers.
#[derive(Clone, Debug)]
pub struct ResponsePlot<'a> {
    pub samples: &'a [[f32; 2]],
    pub accent: Color,
    pub stroke_width: f32,
    pub fill_alpha: Option<f32>,
    pub grid_rows: usize,
    pub grid_cols: usize,
    pub reference: Option<(&'a [[f32; 2]], Color)>,
    pub handles: &'a [PlotHandle],
    pub axis_label: Option<&'a str>,
}

impl<'a> ResponsePlot<'a> {
    pub const fn new(samples: &'a [[f32; 2]], accent: Color) -> Self {
        Self {
            samples,
            accent,
            stroke_width: 2.4,
            fill_alpha: Some(0.22),
            grid_rows: 4,
            grid_cols: 8,
            reference: None,
            handles: &[],
            axis_label: None,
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

    pub const fn grid(mut self, rows: usize, cols: usize) -> Self {
        self.grid_rows = rows;
        self.grid_cols = cols;
        self
    }

    pub const fn reference(mut self, curve: &'a [[f32; 2]], color: Color) -> Self {
        self.reference = Some((curve, color));
        self
    }

    pub const fn handles(mut self, handles: &'a [PlotHandle]) -> Self {
        self.handles = handles;
        self
    }

    pub const fn axis_label(mut self, label: Option<&'a str>) -> Self {
        self.axis_label = label;
        self
    }

    pub fn draw(&self, dl: &mut DisplayList, rect: Rect, theme: &Theme) -> ResponsePlotLayout {
        if rect.is_empty() {
            return ResponsePlotLayout {
                inner_plot: rect,
                focal_anchor: rect.center(),
            };
        }

        dl.panel(
            rect,
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.panel,
            1.0,
            0.0,
        );

        let inner_plot = rect.inset(10.0, 10.0);
        if inner_plot.is_empty() {
            return ResponsePlotLayout {
                inner_plot,
                focal_anchor: rect.center(),
            };
        }

        // 1. Horizontal & vertical studio graticules.
        let rows = self.grid_rows.max(1);
        for i in 0..=rows {
            let gy = inner_plot.y + inner_plot.h * (i as f32 / rows as f32);
            let major = rows.is_multiple_of(2) && i == rows / 2;
            dl.fill(
                Rect::new(inner_plot.x, gy, inner_plot.w, 1.0),
                theme.grid_line(major),
            );
        }
        let cols = self.grid_cols.max(1);
        for i in 0..=cols {
            let gx = inner_plot.x + inner_plot.w * (i as f32 / cols as f32);
            let col = if i.is_multiple_of(2) {
                theme.border.grid_beat
            } else {
                theme.grid_line(false)
            };
            dl.fill(Rect::new(gx, inner_plot.y, 1.0, inner_plot.h), col);
        }

        // 2. Optional reference / overlay curve (drawn cleanly behind primary response).
        if let Some((ref_samples, ref_col)) = self.reference {
            let ref_pts = build_curve_pts(inner_plot, ref_samples);
            if ref_pts.len() >= 2 {
                dl.polyline(&ref_pts, 1.4, theme.dimmed(ref_col, 0.65), 0.0, None);
            }
        }

        // 3. Primary analytical response curve with optional baseline fill.
        let pts = build_curve_pts(inner_plot, self.samples);
        if pts.len() >= 2 {
            dl.polyline(
                &pts,
                self.stroke_width,
                self.accent,
                theme.glow.scope,
                self.fill_alpha.map(|a| (inner_plot.bottom(), a)),
            );
        }

        // 4. Optional interactive handle markers.
        let mut focal_anchor = inner_plot.center();
        for h in self.handles {
            let xn = if h.x_norm.is_finite() {
                h.x_norm.clamp(0.0, 1.0)
            } else {
                0.5
            };
            let yn = if h.y_norm.is_finite() {
                h.y_norm.clamp(0.0, 1.0)
            } else {
                0.5
            };
            let px = inner_plot.x + inner_plot.w * xn;
            let py = inner_plot.bottom() - inner_plot.h * yn;

            let r = if h.selected { 6.0 } else { 4.5 };
            let col = h.color.unwrap_or(if h.selected {
                theme.accent.edit
            } else {
                self.accent
            });
            dl.panel(
                Rect::new(px - r, py - r, r * 2.0, r * 2.0),
                if h.selected {
                    col
                } else {
                    theme.surface.elevated
                },
                col,
                3.0,
                1.6,
                if h.selected {
                    theme.glow.edit_border * 0.8
                } else {
                    theme.glow.scope * 0.4
                },
            );

            if h.selected {
                focal_anchor = [px, py];
                if let Some(lbl) = &h.label {
                    let st = PillStyle::badge(col, theme);
                    let bw = measure_pill_width(lbl, st, theme);
                    let bx = (px - bw * 0.5)
                        .clamp(inner_plot.x, (inner_plot.right() - bw).max(inner_plot.x));
                    let by = if py - 28.0 >= inner_plot.y {
                        py - 28.0
                    } else {
                        (py + 10.0).min(inner_plot.bottom() - 20.0)
                    };
                    draw_pill(dl, Rect::new(bx, by, bw, 19.0), lbl, st, theme);
                }
            }
        }

        if let Some(axis_lbl) = self.axis_label {
            draw_mono_text(
                dl,
                Rect::new(
                    inner_plot.x + 8.0,
                    inner_plot.y + 4.0,
                    (inner_plot.w - 16.0).max(0.0),
                    18.0,
                ),
                axis_lbl,
                10.0,
                false,
                theme.text.muted,
                TextAlign::Left,
                theme,
            );
        }

        ResponsePlotLayout {
            inner_plot,
            focal_anchor,
        }
    }
}

/// Control variant rendered on the right half of a [`ControlRow`].
#[derive(Clone, Debug)]
pub enum ControlRowKind<'a> {
    Bar {
        base_norm: f32,
        effective_norm: f32,
        default_norm: Option<f32>,
        bipolar: bool,
        modulated: bool,
    },
    Toggle {
        on: bool,
    },
    Choice {
        options: &'a [String],
        selected: usize,
    },
    Popup {
        value: &'a str,
    },
    Text {
        text: &'a str,
        editing: bool,
    },
    Trigger {
        action_label: &'a str,
    },
    InlineEdit {
        buffer: &'a str,
    },
}

/// Unified tagged parameter/control row with optional `SafeTag` keycap, label, value readout,
/// bar/toggle/choice/popup/text/trigger control, bipolar center tick, and modulation indicator.
#[derive(Clone, Debug)]
pub struct ControlRow<'a> {
    pub tag: Option<&'a str>,
    pub label: &'a str,
    pub value_label: &'a str,
    pub selected: bool,
    pub focused: bool,
    pub accent: Option<Color>,
    pub kind: ControlRowKind<'a>,
}

const CHOICE_PILL_H: f32 = 22.0;
const CHOICE_PILL_GAP: f32 = 4.0;

/// Deterministically pack `options` into crisp horizontal pill rows inside `avail_w`
/// without clipping or overflowing (used for `SegmentedChoice` with >3 options).
fn pack_choice_pills(
    options: &[String],
    avail_w: f32,
    theme: &Theme,
) -> (Vec<(usize, f32, f32, f32)>, usize) {
    let max_w = avail_w.max(24.0);
    let mut style = PillStyle::subtle(theme);
    style.pad_x = 7.0;
    let mut placed = Vec::with_capacity(options.len());
    let mut row = 0_usize;
    let mut x = 0.0_f32;
    for (idx, opt) in options.iter().enumerate() {
        let w = measure_pill_width(opt, style, theme).clamp(28.0, max_w);
        if x > 0.0 && x + w > max_w + 0.5 {
            row += 1;
            x = 0.0;
        }
        placed.push((idx, x, row as f32 * (CHOICE_PILL_H + CHOICE_PILL_GAP), w));
        x += w + CHOICE_PILL_GAP;
    }
    (placed, row + 1)
}

impl<'a> ControlRow<'a> {
    /// Compute the exact control-region width inside a row of width `total_w`.
    fn control_width_for(&self, total_w: f32) -> f32 {
        let tag_space = if self.tag.is_some() { 30.0 } else { 0.0 };
        let label_w = (total_w * 0.26).clamp(84.0, 124.0);
        (total_w - 8.0 - tag_space - label_w - 8.0 - 8.0).max(24.0)
    }

    /// Preferred vertical row height in logical pixels so multi-option `SegmentedChoice` rows
    /// wrap cleanly onto 2+ pill lines without clipping or overlapping.
    pub fn preferred_height(&self, total_w: f32, theme: &Theme) -> f32 {
        match &self.kind {
            ControlRowKind::Choice { options, .. } if options.len() > 3 => {
                let ctrl_w = self.control_width_for(total_w);
                let (_, lines) = pack_choice_pills(options, ctrl_w, theme);
                let ctrl_h = lines as f32 * CHOICE_PILL_H
                    + (lines.saturating_sub(1) as f32) * CHOICE_PILL_GAP;
                (ctrl_h + 12.0).max(36.0)
            }
            _ => 36.0,
        }
    }

    pub fn draw(&self, dl: &mut DisplayList, rect: Rect, theme: &Theme) {
        if rect.is_empty() {
            return;
        }
        let (bg, border, label_col) = theme.row_colors(self.selected, self.focused);
        let active_accent = self.accent.unwrap_or(if self.focused {
            theme.accent.edit
        } else {
            theme.accent.focus
        });
        if self.selected || self.focused {
            dl.panel(
                rect,
                bg,
                border,
                theme.radii.pill,
                1.25,
                if self.focused {
                    theme.glow.edit_border * 0.4
                } else {
                    0.0
                },
            );
        } else {
            dl.rounded(rect, bg, theme.radii.pill);
        }

        let header_h = rect.h.min(36.0);
        let mut lx = rect.x + 8.0;
        if let Some(tag) = self.tag {
            let tag_h = (header_h - 14.0).clamp(16.0, 20.0);
            let tag_y = rect.y + (header_h - tag_h) * 0.5;
            let tag_w = draw_safe_tag(
                dl,
                lx,
                tag_y,
                tag_h,
                tag,
                self.focused,
                active_accent,
                theme,
            );
            lx += tag_w + 8.0;
        }

        let label_w = (rect.w * 0.26).clamp(84.0, 124.0);
        draw_mono_text(
            dl,
            Rect::new(lx, rect.y, label_w, header_h),
            self.label,
            theme.font.body,
            self.focused || self.selected,
            label_col,
            TextAlign::Left,
            theme,
        );

        let ctrl_x = lx + label_w + 8.0;
        let ctrl_rect = Rect::new(
            ctrl_x,
            rect.y + 6.0,
            (rect.right() - 8.0 - ctrl_x).max(24.0),
            (rect.h - 12.0).max(12.0),
        );

        match &self.kind {
            ControlRowKind::InlineEdit { buffer } => {
                let txt = format!("= {buffer}▌");
                draw_pill(
                    dl,
                    ctrl_rect,
                    &txt,
                    PillStyle::badge(theme.accent.edit, theme),
                    theme,
                );
            }
            ControlRowKind::Toggle { on } => {
                let lbl = if *on { "ON" } else { "OFF" };
                let st = if *on {
                    PillStyle::solid_accent(theme.accent.playhead, 0.25, theme)
                } else {
                    PillStyle::subtle(theme)
                };
                let w = measure_pill_width(lbl, st, theme).max(52.0);
                draw_pill(
                    dl,
                    Rect::new(ctrl_rect.right() - w, ctrl_rect.y, w, ctrl_rect.h),
                    lbl,
                    st,
                    theme,
                );
            }
            ControlRowKind::Choice { options, selected } => {
                if options.is_empty() {
                    return;
                }
                if options.len() <= 3 {
                    let gap = CHOICE_PILL_GAP;
                    let seg_w = ((ctrl_rect.w - gap * (options.len().saturating_sub(1) as f32))
                        / options.len() as f32)
                        .max(24.0);
                    for (i, opt) in options.iter().enumerate() {
                        let is_sel = i == *selected;
                        let st = if is_sel {
                            PillStyle::badge(theme.accent.focus, theme)
                        } else {
                            PillStyle::subtle(theme)
                        };
                        draw_pill(
                            dl,
                            Rect::new(
                                ctrl_rect.x + i as f32 * (seg_w + gap),
                                ctrl_rect.y,
                                seg_w,
                                ctrl_rect.h,
                            ),
                            opt,
                            st,
                            theme,
                        );
                    }
                } else {
                    let (placed, _) = pack_choice_pills(options, ctrl_rect.w, theme);
                    for (idx, px, py, pw) in placed {
                        let is_sel = idx == *selected;
                        let mut st = if is_sel {
                            PillStyle::badge(theme.accent.focus, theme)
                        } else {
                            PillStyle::subtle(theme)
                        };
                        st.pad_x = 7.0;
                        let pill_rect = Rect::new(
                            ctrl_rect.x + px,
                            ctrl_rect.y + py,
                            pw.min((ctrl_rect.w - px).max(16.0)),
                            CHOICE_PILL_H.min((ctrl_rect.bottom() - (ctrl_rect.y + py)).max(12.0)),
                        );
                        draw_pill(dl, pill_rect, &options[idx], st, theme);
                    }
                }
            }
            ControlRowKind::Bar {
                base_norm,
                effective_norm,
                default_norm,
                bipolar,
                modulated,
            } => {
                let is_mod = *modulated || (effective_norm - base_norm).abs() > 0.005;
                let mod_dot_space = if is_mod { 12.0 } else { 0.0 };
                let val_w = 72.0_f32.min(ctrl_rect.w * 0.42);
                let bar_w = (ctrl_rect.w - val_w - mod_dot_space - 8.0).max(24.0);

                if is_mod {
                    dl.rounded_glow(
                        Rect::new(
                            ctrl_rect.x,
                            ctrl_rect.y + (ctrl_rect.h - 6.0) * 0.5,
                            6.0,
                            6.0,
                        ),
                        theme.accent.modulation,
                        3.0,
                        theme.glow.override_bar * 0.5,
                    );
                }

                draw_norm_gauge(
                    dl,
                    Rect::new(
                        ctrl_rect.x + mod_dot_space,
                        ctrl_rect.y + (ctrl_rect.h - 8.0) * 0.5,
                        bar_w,
                        8.0,
                    ),
                    NormGaugeSpec {
                        base_norm: *base_norm,
                        effective_norm: *effective_norm,
                        default_norm: *default_norm,
                        bipolar: *bipolar,
                        accent: active_accent,
                        emissive: 0.0,
                    },
                    theme,
                );
                draw_mono_text(
                    dl,
                    Rect::new(ctrl_rect.right() - val_w, ctrl_rect.y, val_w, ctrl_rect.h),
                    self.value_label,
                    theme.font.small,
                    true,
                    if is_mod {
                        theme.accent.modulation
                    } else {
                        theme.text.primary
                    },
                    TextAlign::Right,
                    theme,
                );
            }
            ControlRowKind::Popup { value } => {
                let lbl = format!("◂ {value} ▸");
                let st = if self.focused {
                    PillStyle::badge(theme.accent.edit, theme)
                } else {
                    PillStyle::subtle(theme)
                };
                draw_pill(dl, ctrl_rect, &lbl, st, theme);
            }
            ControlRowKind::Text { text, editing } => {
                let shown = if *editing {
                    format!("{text}▌")
                } else if text.is_empty() {
                    "(none)".into()
                } else {
                    truncate_mono_path(text, ctrl_rect.w - 14.0, theme.font.small, theme)
                };
                let st = if *editing {
                    PillStyle::badge(theme.accent.edit, theme)
                } else {
                    PillStyle::subtle(theme)
                };
                draw_pill(dl, ctrl_rect, &shown, st, theme);
            }
            ControlRowKind::Trigger { action_label } => {
                let st = if self.focused {
                    PillStyle::solid_accent(theme.accent.edit, 0.35, theme)
                } else {
                    PillStyle::badge(theme.accent.focus, theme)
                };
                draw_pill(dl, ctrl_rect, action_label, st, theme);
            }
        }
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

    #[test]
    fn response_plot_handles_empty_single_reference_and_markers() {
        let theme = Theme::studio_light();
        let rect = Rect::new(10.0, 10.0, 320.0, 160.0);
        let mut dl = DisplayList::new(400.0, 240.0, 1.0);

        // Empty curve renders frame + grid without panicking.
        let layout_empty = ResponsePlot::new(&[], theme.accent.routing).draw(&mut dl, rect, &theme);
        assert!(!layout_empty.inner_plot.is_empty());

        // Single-sample curve + reference + selected handle renders cleanly with finite vertices.
        dl.clear();
        let one = [[0.5, 0.75]];
        let ref_curve = [[0.0, 0.0], [1.0, 1.0]];
        let handles = [PlotHandle {
            x_norm: 0.5,
            y_norm: 0.75,
            selected: true,
            label: Some("#1 Peak".into()),
            color: None,
        }];
        let layout = ResponsePlot::new(&one, theme.accent.modulation)
            .reference(&ref_curve, theme.text.muted)
            .handles(&handles)
            .axis_label(Some("20 Hz — 20 kHz"))
            .draw(&mut dl, rect, &theme);
        assert!(layout.focal_anchor[0].is_finite() && layout.focal_anchor[1].is_finite());
        assert!(!dl.base.curve_vertices.is_empty());
        assert!(dl
            .base
            .curve_vertices
            .iter()
            .all(|v| v.pos[0].is_finite() && v.pos[1].is_finite()));
    }

    #[test]
    fn control_row_renders_bipolar_modulated_toggle_and_choice_variants() {
        let theme = Theme::cadence_dark();
        let mut dl = DisplayList::new(500.0, 240.0, 1.0);
        let opts = vec!["Low".into(), "Mid".into(), "High".into()];

        ControlRow {
            tag: Some("p"),
            label: "Pan",
            value_label: "L25",
            selected: true,
            focused: true,
            accent: None,
            kind: ControlRowKind::Bar {
                base_norm: 0.35,
                effective_norm: 0.62,
                default_norm: Some(0.5),
                bipolar: true,
                modulated: true,
            },
        }
        .draw(&mut dl, Rect::new(10.0, 10.0, 440.0, 36.0), &theme);

        ControlRow {
            tag: Some("m"),
            label: "Bypass",
            value_label: "ON",
            selected: false,
            focused: false,
            accent: None,
            kind: ControlRowKind::Toggle { on: true },
        }
        .draw(&mut dl, Rect::new(10.0, 52.0, 440.0, 36.0), &theme);

        ControlRow {
            tag: Some("s"),
            label: "Slope",
            value_label: "Mid",
            selected: false,
            focused: false,
            accent: None,
            kind: ControlRowKind::Choice {
                options: &opts,
                selected: 1,
            },
        }
        .draw(&mut dl, Rect::new(10.0, 94.0, 440.0, 36.0), &theme);

        assert_eq!(dl.clip_depth(), 1);
        assert!(!dl.base.quads.is_empty());
        assert!(!dl.base.glyphs.is_empty());
    }
}
