//! Reusable studio DSP meter & oscilloscope widget primitives composed across
//! decks, chrome bars, and overlays:
//! - [`StereoMeter`]: calibrated `-60..+6 dBFS` stereo level meter with `0 dB` hairline,
//!   independent L/R peak + darker inner L/R RMS fill, peak-hold ticks, pre-fader input
//!   ticks, honest `HOT` vs `CLIP` headroom coloring, and optional live stereo phase
//!   correlation bar (`-1..+1`)
//! - [`GrMeter`]: dynamics gain-reduction bar + peak-hold tick + optional dB readout
//! - [`Oscilloscope`]: silence-floored (`< 1e-4`), trigger-locked rising-zero-crossing
//!   phosphor scope with zero-line, ±6 dB graticules, translucent fill, and peak glow

use crate::display::{DisplayList, Rect, TextAlign};
use crate::theme::{Color, Theme};
use cadence_app::view::visible_gain_reduction_db;
pub use cadence_app::view::{StereoMeterNorms, METER_GRATICULE_NORMS, METER_ZERO_DB_NORM};

/// Default silence threshold below which [`Oscilloscope`] renders a calm center baseline.
pub const DEFAULT_SCOPE_SILENCE_FLOOR: f32 = 1e-4;

#[inline]
fn sanitize_norm(n: f32) -> f32 {
    if n.is_finite() {
        n.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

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

/// Height reserved by a horizontal stereo meter and its matching axis labels.
pub(crate) fn correlation_height(height: f32, theme: &Theme) -> f32 {
    (height * 0.24).clamp(theme.scale_px(4.0), theme.scale_px(6.0))
}

/// Render a live stereo phase correlation bar (`-1.0` inverted .. `0.0` uncorrelated .. `+1.0` mono/in-phase)
/// with green (`>= +0.25`), amber (`0.0..+0.25`), and red (`< 0.0`) polarity indicator.
pub fn draw_phase_correlation_bar(
    dl: &mut DisplayList,
    rect: Rect,
    correlation: f32,
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }
    let corr = if correlation.is_finite() {
        correlation.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let radius = (rect.h * 0.4).clamp(1.0, 2.5);
    dl.panel(
        rect,
        theme.meter.track_bg,
        theme.border.subtle,
        radius,
        theme.stroke.hairline,
        theme.glow.none,
    );
    let inner = rect.inset(1.0, 1.0);
    if inner.is_empty() {
        return;
    }

    let center_x = inner.x + inner.w * 0.5;
    let fill_col = if corr < 0.0 {
        theme.meter.clip
    } else if corr < 0.25 {
        theme.meter.high
    } else {
        theme.meter.mid
    };
    let glow = if corr < -0.25 {
        theme.glow.clip * 0.45
    } else {
        0.0
    };

    let norm_pos = (corr + 1.0) * 0.5;
    let target_x = inner.x + inner.w * norm_pos;
    let seg_x = center_x.min(target_x);
    let seg_w = (target_x - center_x).abs();
    if seg_w > 0.5 {
        dl.rounded_glow(
            Rect::new(seg_x, inner.y, seg_w, inner.h),
            theme.dimmed(fill_col, theme.opacity.prominent),
            1.0,
            glow,
        );
    }

    // Center `0` phase reference hairline.
    dl.fill(
        Rect::new(center_x - 0.5, inner.y, 1.0, inner.h),
        theme.dimmed(theme.meter.zero_db, theme.opacity.secondary),
    );

    // Crisp polarity tick at exact correlation value.
    let tick_x = (target_x - 1.0).clamp(inner.x, (inner.right() - 2.0).max(inner.x));
    dl.fill(
        Rect::new(tick_x, inner.y, 2.0_f32.min(inner.w), inner.h),
        fill_col,
    );
}

/// Calibrated `-60..+6 dBFS` vertical or horizontal stereo level meter featuring:
/// - `0 dBFS` unity reference hairline and `-48/-24/-12/-6 dB` graticules
/// - Independent L/R post-fader peak bars + optional darker inner L/R RMS fill
/// - Optional L/R peak-hold ticks and pre-fader input level / input hold ticks
/// - Honest `HOT` (`> 0 dBFS` 32-bit float headroom) vs `CLIP` (Master post-fader digital clip)
/// - Optional live stereo phase correlation bar (`-1..+1`)
#[derive(Clone, Copy, Debug)]
pub struct StereoMeter {
    pub norms: StereoMeterNorms,
    pub hot: bool,
    pub clipped: bool,
    pub is_master: bool,
    pub correlation: Option<f32>,
    pub orientation: MeterOrientation,
    pub channel_gap: f32,
    pub show_graticules: bool,
    pub observed: bool,
}

impl StereoMeter {
    pub const fn from_norms(norms: StereoMeterNorms) -> Self {
        Self {
            norms,
            hot: false,
            clipped: false,
            is_master: false,
            correlation: norms.correlation,
            orientation: MeterOrientation::Auto,
            channel_gap: 2.5,
            show_graticules: true,
            observed: true,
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

    pub const fn is_master(mut self, is_master: bool) -> Self {
        self.is_master = is_master;
        self
    }

    pub const fn correlation(mut self, correlation: f32) -> Self {
        self.correlation = Some(correlation);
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

    pub const fn show_graticules(mut self, show: bool) -> Self {
        self.show_graticules = show;
        self
    }

    pub const fn observed(mut self, observed: bool) -> Self {
        self.observed = observed;
        self
    }

    pub fn draw(&self, dl: &mut DisplayList, rect: Rect, theme: &Theme) {
        if rect.is_empty() {
            return;
        }
        let horizontal = self.orientation.is_horizontal(rect);
        let gap = self.channel_gap.max(0.0);

        // Optional stereo phase correlation strip docked cleanly along the bottom edge.
        let (meter_rect, corr_rect) = if self.correlation.is_some() && rect.h >= 16.0 {
            let corr_h = if horizontal {
                correlation_height(rect.h, theme)
            } else {
                theme.scale_px(6.0)
            };
            let (top, bot) = rect.split_bottom(corr_h);
            (
                Rect::new(top.x, top.y, top.w, (top.h - gap.min(3.0)).max(0.0)),
                Some(bot),
            )
        } else {
            (rect, None)
        };

        let (left_rect, right_rect) = if horizontal {
            let bar_h = ((meter_rect.h - gap) * 0.5).max(1.0);
            (
                Rect::new(meter_rect.x, meter_rect.y, meter_rect.w, bar_h),
                Rect::new(
                    meter_rect.x,
                    meter_rect.y + bar_h + gap,
                    meter_rect.w,
                    bar_h,
                ),
            )
        } else {
            let bar_w = ((meter_rect.w - gap) * 0.5).max(1.0);
            (
                Rect::new(meter_rect.x, meter_rect.y, bar_w, meter_rect.h),
                Rect::new(
                    meter_rect.x + bar_w + gap,
                    meter_rect.y,
                    bar_w,
                    meter_rect.h,
                ),
            )
        };

        for (side, ch_rect) in [left_rect, right_rect].into_iter().enumerate() {
            self.draw_channel(dl, ch_rect, side, horizontal, theme);
        }

        if let (Some(corr), Some(crect)) = (self.correlation, corr_rect) {
            draw_phase_correlation_bar(dl, crect, corr, theme);
        }
    }

    fn draw_channel(
        &self,
        dl: &mut DisplayList,
        rect: Rect,
        side: usize,
        horizontal: bool,
        theme: &Theme,
    ) {
        if rect.is_empty() {
            return;
        }
        let radius = (rect.w.min(rect.h) * 0.35).clamp(1.0, 2.5);
        dl.panel(
            rect,
            theme.meter.track_bg,
            theme.border.subtle,
            radius,
            theme.stroke.hairline,
            theme.glow.none,
        );
        let inner = rect.inset(1.0, 1.0);
        if inner.is_empty() {
            return;
        }

        // Subtle headroom band above 0 dBFS.
        let headroom_tint = if self.is_master || self.clipped {
            theme.translucent_tint(theme.meter.clip, 0.11)
        } else {
            theme.translucent_tint(theme.meter.hot, 0.10)
        };
        let headroom_rect = if horizontal {
            let zx = inner.x + inner.w * METER_ZERO_DB_NORM;
            Rect::new(zx, inner.y, (inner.right() - zx).max(0.0), inner.h)
        } else {
            let zy = inner.bottom() - inner.h * METER_ZERO_DB_NORM;
            Rect::new(inner.x, inner.y, inner.w, (zy - inner.y).max(0.0))
        };
        if !headroom_rect.is_empty() {
            dl.fill(headroom_rect, headroom_tint);
        }

        // Subtle studio dB graticules (-48, -24, -12, -6 dB).
        if self.show_graticules {
            for norm in METER_GRATICULE_NORMS {
                let g = if horizontal {
                    Rect::new(inner.x + inner.w * norm, inner.y, 1.0, inner.h)
                } else {
                    Rect::new(inner.x, inner.bottom() - inner.h * norm, inner.w, 1.0)
                };
                dl.fill(g, theme.border.grid_step);
            }
        }

        if self.observed {
            let peak_norm = sanitize_norm(self.norms.peak_norm[side]);
            let over_unity = peak_norm > METER_ZERO_DB_NORM || self.hot || self.clipped;
            let clip_color = if self.is_master || self.clipped {
                theme.meter.clip
            } else {
                theme.meter.hot
            };
            let clip_glow = if self.is_master || self.clipped {
                theme.glow.clip
            } else {
                theme.glow.override_bar * 0.55
            };

            // Pre-fader input indicator tick/edge line.
            if let Some(in_norms) = self.norms.input_norm {
                let in_norm = sanitize_norm(in_norms[side]);
                if in_norm > 0.01 {
                    let in_col = if in_norm > METER_ZERO_DB_NORM {
                        theme.meter.hot
                    } else {
                        theme.meter.pre_fader
                    };
                    let in_rect = if horizontal {
                        Rect::new(
                            inner.x,
                            inner.y,
                            (inner.w * in_norm).clamp(0.0, inner.w),
                            1.5_f32.min(inner.h * 0.3),
                        )
                    } else {
                        let ih = (inner.h * in_norm).clamp(0.0, inner.h);
                        Rect::new(inner.x, inner.bottom() - ih, 1.5_f32.min(inner.w * 0.3), ih)
                    };
                    dl.fill(in_rect, theme.dimmed(in_col, theme.opacity.strong));
                }
            }
            if let Some(in_holds) = self.norms.input_hold_norm {
                let ihn = sanitize_norm(in_holds[side]);
                if ihn > 0.02 {
                    let in_col = if ihn > METER_ZERO_DB_NORM {
                        theme.meter.hot
                    } else {
                        theme.meter.pre_fader
                    };
                    let tick = if horizontal {
                        let tx = (inner.x + inner.w * ihn - 0.75)
                            .clamp(inner.x, (inner.right() - 1.5).max(inner.x));
                        Rect::new(tx, inner.y, 1.5, (inner.h * 0.45).max(2.0))
                    } else {
                        let ty = (inner.bottom() - inner.h * ihn - 0.75)
                            .clamp(inner.y, (inner.bottom() - 1.5).max(inner.y));
                        Rect::new(inner.x, ty, (inner.w * 0.45).max(2.0), 1.5)
                    };
                    dl.fill(tick, in_col);
                }
            }

            // Segmented studio color ramp on -60..+6 dBFS for post-fader peak.
            let b_low = METER_GRATICULE_NORMS[1];
            let b_mid = METER_GRATICULE_NORMS[3];
            let b_zero = METER_ZERO_DB_NORM;
            let bands: [(f32, f32, Color, f32); 4] = [
                (0.0, b_low, theme.meter.low, 0.0),
                (b_low, b_mid, theme.meter.mid, 0.0),
                (b_mid, b_zero, theme.meter.high, 0.0),
                (b_zero, 1.0, clip_color, clip_glow),
            ];
            for (b0, b1, col, glow) in bands {
                if peak_norm <= b0 {
                    break;
                }
                let seg_end = peak_norm.min(b1);
                let seg_rect = if horizontal {
                    Rect::new(
                        inner.x + inner.w * b0,
                        inner.y,
                        inner.w * (seg_end - b0),
                        inner.h,
                    )
                } else {
                    let y1 = inner.bottom() - inner.h * b0;
                    let y0 = inner.bottom() - inner.h * seg_end;
                    Rect::new(inner.x, y0, inner.w, (y1 - y0).max(0.0))
                };
                dl.rounded_glow(seg_rect, col, 1.0, glow);
            }

            // Darker inner L/R RMS core fill segmented across the same dB color bands
            // so average loudness reads cleanly inside peak excursions.
            if let Some(rms_vals) = self.norms.rms_norm {
                let rms_norm = sanitize_norm(rms_vals[side]).min(peak_norm);
                if rms_norm > 0.01 {
                    let inset_x = (inner.w * 0.22).min(2.0);
                    let inset_y = (inner.h * 0.22).min(2.0);
                    for (b0, b1, col, _) in bands {
                        if rms_norm <= b0 {
                            break;
                        }
                        let seg_end = rms_norm.min(b1);
                        let rms_dark = theme.meter_rms_core(col);
                        let rms_rect = if horizontal {
                            Rect::new(
                                inner.x + inner.w * b0,
                                inner.y + inset_y,
                                inner.w * (seg_end - b0),
                                (inner.h - inset_y * 2.0).max(1.0),
                            )
                        } else {
                            let y1 = inner.bottom() - inner.h * b0;
                            let y0 = inner.bottom() - inner.h * seg_end;
                            Rect::new(
                                inner.x + inset_x,
                                y0,
                                (inner.w - inset_x * 2.0).max(1.0),
                                (y1 - y0).max(0.0),
                            )
                        };
                        dl.fill(rms_rect, rms_dark);
                    }
                }
            }

            // Peak-hold tick.
            if let Some(holds) = self.norms.hold_norm {
                let hnorm = sanitize_norm(holds[side]);
                if hnorm > 0.015 {
                    let tick_col = if hnorm > METER_ZERO_DB_NORM {
                        clip_color
                    } else {
                        theme.meter.hold_tick
                    };
                    let tick = if horizontal {
                        let tx = (inner.x + inner.w * hnorm - 0.75)
                            .clamp(inner.x, (inner.right() - 1.5).max(inner.x));
                        Rect::new(tx, inner.y, 1.5, inner.h)
                    } else {
                        let ty = (inner.bottom() - inner.h * hnorm - 0.75)
                            .clamp(inner.y, (inner.bottom() - 1.5).max(inner.y));
                        Rect::new(inner.x, ty, inner.w, 1.5)
                    };
                    dl.fill(tick, tick_col);
                }
            }

            // Upper-bound headroom latch cap (`!CLIP` red vs `HOT` amber).
            if self.clipped || over_unity {
                let cap_len = if self.clipped { 3.5 } else { 2.0 };
                let cap = if horizontal {
                    Rect::new(
                        (inner.right() - cap_len).max(inner.x),
                        inner.y,
                        cap_len.min(inner.w),
                        inner.h,
                    )
                } else {
                    Rect::new(inner.x, inner.y, inner.w, cap_len.min(inner.h))
                };
                dl.rounded_glow(cap, clip_color, 1.0, clip_glow * 0.75);
            }
        }

        // Crisp `0 dBFS` unity reference hairline drawn strictly on top.
        let zero_line = if horizontal {
            Rect::new(
                inner.x + inner.w * METER_ZERO_DB_NORM - 0.5,
                inner.y,
                1.0,
                inner.h,
            )
        } else {
            Rect::new(
                inner.x,
                inner.bottom() - inner.h * METER_ZERO_DB_NORM - 0.5,
                inner.w,
                1.0,
            )
        };
        dl.fill(
            zero_line,
            theme.dimmed(theme.meter.zero_db, theme.opacity.subdued),
        );
    }
}

/// Dynamics gain-reduction meter (`0..max_db`, default `24 dB`) with peak-hold tick
/// and optional formatted dB readout.
///
/// Vertical meters descend from top (`0 dB` at top); horizontal meters extend right-to-left
/// from `0 dB` at the right edge.
#[derive(Clone, Copy, Debug)]
pub struct GrMeter {
    gr_db: f32,
    gr_hold_db: f32,
    max_db: f32,
    orientation: MeterOrientation,
    show_readout: bool,
    alert: GrAlert,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum GrAlert {
    Standard,
    Compressor,
}

impl GrMeter {
    pub(crate) const DEFAULT_RANGE_DB: f32 = 24.0;

    pub fn new(gr_db: f32, gr_hold_db: f32) -> Self {
        let gr_db = if gr_db.is_finite() {
            gr_db.max(0.0)
        } else {
            0.0
        };
        let gr_hold_db = if gr_hold_db.is_finite() {
            gr_hold_db.max(gr_db)
        } else {
            gr_db
        };
        Self {
            gr_db,
            gr_hold_db,
            max_db: Self::DEFAULT_RANGE_DB,
            orientation: MeterOrientation::Auto,
            show_readout: false,
            alert: GrAlert::Standard,
        }
    }

    pub fn max_db(mut self, max_db: f32) -> Self {
        if max_db.is_finite() && max_db > 0.0 {
            self.max_db = max_db;
        }
        self
    }

    pub(crate) fn alert(mut self, alert: GrAlert) -> Self {
        self.alert = alert;
        self
    }

    pub(crate) fn active(&self) -> bool {
        visible_gain_reduction_db(self.gr_hold_db)
    }

    pub(crate) fn readout_color(&self, theme: &Theme) -> Color {
        let (live, held) = match self.alert {
            GrAlert::Standard => (6.0, 9.0),
            GrAlert::Compressor => (9.0, 12.0),
        };
        if self.gr_db >= live || self.gr_hold_db >= held {
            theme.meter.clip
        } else if self.active() {
            theme.meter.gr
        } else {
            theme.text.muted
        }
    }

    /// A single-value badge shows the held reduction after the live signal subsides.
    pub(crate) fn compact_readout(&self, tag: &str) -> String {
        if visible_gain_reduction_db(self.gr_db) {
            format!("{tag} -{:.1}", self.gr_db)
        } else if self.active() {
            format!("{tag} -{:.1}", self.gr_hold_db)
        } else {
            format!("{tag} 0.0")
        }
    }

    pub(crate) fn readout(&self, include_hold: bool) -> String {
        let gr = self.gr_db;
        let hold = self.gr_hold_db;
        if !self.active() {
            "0.0 dB".into()
        } else if include_hold && hold > gr + Self::HOLD_GAP_DB {
            format!("-{gr:.1} (pk -{hold:.1})")
        } else {
            format!("-{gr:.1} dB")
        }
    }

    // Reserve a second reading for a distinct peak on a one-decimal display.
    const HOLD_GAP_DB: f32 = 0.15;

    pub const fn orientation(mut self, orientation: MeterOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    pub const fn show_readout(mut self, show: bool) -> Self {
        self.show_readout = show;
        self
    }

    pub fn draw(&self, dl: &mut DisplayList, rect: Rect, theme: &Theme) {
        if rect.is_empty() {
            return;
        }
        let horizontal = self.orientation.is_horizontal(rect);

        let (bar_rect, label_rect) = if self.show_readout {
            if horizontal && rect.w >= theme.scale_px(72.0) {
                let (b, l) = rect.split_right(theme.scale_px(48.0));
                (
                    Rect::new(b.x, b.y, (b.w - 4.0).max(0.0), b.h),
                    Some((l, TextAlign::Right)),
                )
            } else if !horizontal && rect.h >= theme.scale_px(34.0) {
                let (b, l) = rect.split_bottom(theme.line_height(theme.font.caption));
                (
                    Rect::new(b.x, b.y, b.w, (b.h - 2.0).max(0.0)),
                    Some((l, TextAlign::Center)),
                )
            } else {
                (rect, None)
            }
        } else {
            (rect, None)
        };

        let radius = (bar_rect.w.min(bar_rect.h) * 0.30).clamp(1.5, 3.0);
        dl.panel(
            bar_rect,
            theme.meter.track_bg,
            theme.border.subtle,
            radius,
            theme.stroke.hairline,
            theme.glow.none,
        );
        let inner = bar_rect.inset(1.0, 1.0);
        if !inner.is_empty() {
            let gr_norm = (self.gr_db / self.max_db).min(1.0);
            let hold_norm = (self.gr_hold_db / self.max_db).min(1.0);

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

        if let Some((lrect, align)) = label_rect {
            dl.text(
                lrect,
                self.readout(false),
                theme.font.micro,
                self.active(),
                self.readout_color(theme),
                align,
            );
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
/// baseline instead of dead noise), rising zero-crossing trigger lock, zero-line and ±6 dB
/// graticules, translucent fill, peak-scaled phosphor glow, and non-finite sample sanitization.
#[derive(Clone, Copy, Debug)]
pub struct Oscilloscope<'a> {
    pub samples: &'a [f32],
    pub color: Color,
    pub stroke_width: f32,
    pub fill_alpha: Option<f32>,
    pub framed: bool,
    pub show_graticules: bool,
    pub trigger_lock: bool,
    pub silence_floor: f32,
}

impl<'a> Oscilloscope<'a> {
    pub const fn new(samples: &'a [f32], color: Color) -> Self {
        Self {
            samples,
            color,
            stroke_width: 1.6,
            fill_alpha: Some(0.16),
            framed: true,
            show_graticules: true,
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

    pub const fn show_graticules(mut self, show: bool) -> Self {
        self.show_graticules = show;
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
                theme.stroke.hairline,
                theme.glow.none,
            );
            let inset = rect.inset(2.5, 2.0);
            if inset.is_empty() {
                return;
            }
            inset
        } else {
            rect
        };

        let mid_y = inner.y + inner.h * 0.5;
        let half_h = inner.h * 0.46;

        if self.show_graticules {
            // Center zero-crossing axis hairline.
            dl.fill(
                Rect::new(inner.x, mid_y - 0.5, inner.w, 1.0),
                theme.border.grid_beat,
            );
            // ±6 dB (±0.5 linear full-scale) reference graticules.
            for sign in [-1.0_f32, 1.0_f32] {
                let gy = mid_y + sign * half_h * 0.5;
                dl.fill(
                    Rect::new(inner.x, gy - 0.5, inner.w, 1.0),
                    theme.border.grid_step,
                );
            }
        }

        let floor = if self.silence_floor.is_finite() && self.silence_floor >= 0.0 {
            self.silence_floor
        } else {
            DEFAULT_SCOPE_SILENCE_FLOOR
        };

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
                theme.dimmed(self.color, theme.opacity.secondary),
                theme.glow.none,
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
        let count = window.iter().step_by(step).count();
        if count < 2 {
            return;
        }
        let denom = (count - 1) as f32;
        let peak_glow = theme.glow.scope * (0.65 + 0.35 * peak_abs.clamp(0.0, 1.0));
        dl.polyline_iter(
            window.iter().step_by(step).enumerate().map(|(i, &s)| {
                let xn = i as f32 / denom;
                let clamped = if s.is_finite() {
                    s.clamp(-1.0, 1.0)
                } else {
                    0.0
                };
                (inner.x + inner.w * xn, mid_y - clamped * half_h)
            }),
            self.stroke_width,
            self.color,
            peak_glow,
            self.fill_alpha.map(|a| (mid_y, a)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_meter_rms_prefader_correlation_and_gr_meter_render_cleanly() {
        for theme in [Theme::cadence_dark(), Theme::studio_light()] {
            let mut dl = DisplayList::new(400.0, 220.0, 1.0);
            // Horizontal Master stereo meter with RMS, hold, pre-fader, clip, and negative correlation.
            StereoMeter::from_norms(StereoMeterNorms {
                peak_norm: [0.88, 1.0],
                rms_norm: Some([0.79, 0.85]),
                hold_norm: Some([0.90, 1.0]),
                input_norm: Some([0.86, 0.89]),
                input_hold_norm: Some([0.88, 0.93]),
                correlation: Some(-0.45),
            })
            .hot(true)
            .clipped(true)
            .is_master(true)
            .orientation(MeterOrientation::Horizontal)
            .draw(&mut dl, Rect::new(10.0, 10.0, 140.0, 26.0), &theme);

            // Vertical stereo meter with positive correlation and NaN sanitization.
            StereoMeter::from_norms(StereoMeterNorms {
                peak_norm: [f32::NAN, 0.82],
                rms_norm: Some([f32::NEG_INFINITY, 0.72]),
                hold_norm: Some([f32::INFINITY, 0.87]),
                ..StereoMeterNorms::default()
            })
            .correlation(0.85)
            .orientation(MeterOrientation::Vertical)
            .draw(&mut dl, Rect::new(160.0, 10.0, 28.0, 120.0), &theme);

            // Vertical & horizontal GR meters with dB readout enabled.
            GrMeter::new(6.5, 9.2)
                .orientation(MeterOrientation::Vertical)
                .show_readout(true)
                .draw(&mut dl, Rect::new(200.0, 10.0, 44.0, 120.0), &theme);
            GrMeter::new(4.0, 7.0)
                .orientation(MeterOrientation::Horizontal)
                .show_readout(true)
                .draw(&mut dl, Rect::new(256.0, 10.0, 120.0, 16.0), &theme);

            assert_eq!(dl.clip_depth(), 1);
            assert!(!dl.base.quads.is_empty());
            assert!(!dl.base.glyphs.is_empty());
            for q in &dl.base.quads {
                assert!(q.rect.iter().all(|v| v.is_finite()));
            }
        }
    }

    #[test]
    fn oscilloscope_silence_floor_trigger_lock_graticules_and_nan_sanitization() {
        let theme = Theme::cadence_dark();
        let rect = Rect::new(10.0, 10.0, 200.0, 60.0);

        // 1. Sub-floor noise (< 1e-4) draws calm center baseline.
        let quiet = vec![5e-5_f32, -4e-5, 2e-5, -1e-5, 3e-5, 0.0];
        let mut dl = DisplayList::new(300.0, 100.0, 1.0);
        Oscilloscope::new(&quiet, theme.accent.playhead)
            .framed(false)
            .draw(&mut dl, rect, &theme);
        assert_eq!(dl.base.curve_vertices.len(), 6);
        let mid_y = rect.y + rect.h * 0.5;
        let avg_y: f32 = dl.base.curve_vertices.iter().map(|v| v.pos[1]).sum::<f32>() / 6.0;
        assert!((avg_y - mid_y).abs() < 1e-3);

        // 2. Framed scope draws panel + zero-line + ±6 dB graticules (4 quads).
        let sine: Vec<f32> = (0..128)
            .map(|i| ((i as f32 / 32.0 + 0.35) * std::f32::consts::TAU).sin() * 0.8)
            .collect();
        let trig = find_rising_zero_crossing(&sine, DEFAULT_SCOPE_SILENCE_FLOOR);
        assert!(trig > 0 && trig < 64);
        assert!(sine[trig - 1] <= 0.0 && sine[trig] >= DEFAULT_SCOPE_SILENCE_FLOOR);

        dl.clear();
        Oscilloscope::new(&sine, theme.accent.routing).draw(&mut dl, rect, &theme);
        assert_eq!(dl.base.quads.len(), 4);
        assert!(!dl.base.curve_vertices.is_empty());
        assert!(dl.base.emissive_count > 0);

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
