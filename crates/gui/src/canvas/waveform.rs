//! Shared waveform peak envelope and framed oscilloscope plot boxes composed by
//! the top chrome bar and sheet preview cards.

use crate::display::{DisplayList, Rect, TextAlign};
use crate::theme::{Color, Theme};
use crate::widgets::primitives::draw_mono_text;
use crate::widgets::studio::Oscilloscope;

/// Shared sample peak envelope plot box composed by `SheetPreviewView::Waveform`.
pub fn draw_waveform_peaks_box(
    dl: &mut DisplayList,
    rect: Rect,
    peaks: &[(f32, f32)],
    wave_color: Color,
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }
    dl.panel(
        rect,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );
    let inner = rect.inset(4.0, 4.0);
    if inner.is_empty() {
        return;
    }

    // Center zero-crossing & ±50% amplitude graticules.
    let mid_y = inner.y + inner.h * 0.5;
    dl.fill(
        Rect::new(inner.x, inner.y + inner.h * 0.25, inner.w, 1.0),
        theme.grid_line(false),
    );
    dl.fill(
        Rect::new(inner.x, inner.y + inner.h * 0.75, inner.w, 1.0),
        theme.grid_line(false),
    );
    dl.fill(
        Rect::new(inner.x, mid_y - 0.5, inner.w, 1.0),
        theme.grid_line(true),
    );

    if peaks.is_empty() {
        draw_mono_text(
            dl,
            inner,
            "No audio buffer loaded — press [e] -> [b] to browse samples",
            theme.font.small,
            false,
            theme.text.muted,
            TextAlign::Center,
            theme,
        );
    } else {
        dl.peak_envelope(inner, peaks, wave_color, theme.glow.scope * 0.75);
    }
}

/// Framed recessed oscilloscope box used in the top chrome bar and Audio I/O telemetry card.
pub fn draw_oscilloscope_box(
    dl: &mut DisplayList,
    rect: Rect,
    samples: &[f32],
    stroke_width: f32,
    wave_color: Color,
    theme: &Theme,
) {
    Oscilloscope::new(samples, wave_color)
        .stroke_width(stroke_width)
        .framed(true)
        .draw(dl, rect, theme);
}
