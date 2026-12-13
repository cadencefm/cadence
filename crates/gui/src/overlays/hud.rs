//! Floating performance HUDs & inspection overlays: Jam HUD, Lane Layer HUD,
//! Event Provenance Inspection, and Inspect/Assets text viewer.
use super::{
    draw_vertical_scrollbar, sheet::draw_footer_hints, OverlaySheet, SCROLLBAR_RESERVE_PX,
};
use crate::display::{centered_window_start, trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitTarget, OverlayHit};
use crate::theme::Theme;
use crate::widgets::layout_stack::CardShell;
use crate::widgets::primitives::draw_glass_top_sheen;
use cadence_app::view::{midi_note_str, InspectionViewport, JamHudView, LaneLayerView};
use cadence_app::EventInspectionView;

pub(super) fn draw_event_inspection(
    dl: &mut DisplayList,
    rect: Rect,
    insp: &EventInspectionView,
    theme: &Theme,
) {
    let inner = OverlaySheet::open(
        dl,
        rect,
        "EVENT PROVENANCE  ·  SOURCE GRAPH",
        theme.accent.modulation,
        theme,
    )
    .body;
    dl.with_clip(inner, |dl| {
        let cw = theme.char_width(theme.font.small);
        if let Some(n) = &insp.event {
            let max_hdr = (inner.w / theme.char_width(theme.font.body))
                .floor()
                .max(12.0) as usize;
            let note_lbl = insp
                .event_note_name
                .as_deref()
                .unwrap_or_else(|| midi_note_str(n.midi));
            let hdr = format!(
                "{}  ·  vel {:.0}%  ·  gate {:.2}  ·  {}",
                note_lbl,
                n.velocity * 100.0,
                n.gate,
                if n.local_exception {
                    "LOCAL EXCEPTION"
                } else {
                    "SOURCE RESULT"
                }
            );
            dl.text(
                Rect::new(inner.x, inner.y, inner.w, 22.0),
                trim_label(&hdr, max_hdr),
                theme.font.body,
                true,
                theme.accent.focus,
                TextAlign::Left,
            );
        }
        if let Some(summary) = insp.summary.first() {
            let max_sum = (inner.w / cw).floor().max(12.0) as usize;
            dl.text(
                Rect::new(inner.x, inner.y + 24.0, inner.w, 20.0),
                trim_label(summary.as_str(), max_sum),
                theme.font.small,
                false,
                theme.text.secondary,
                TextAlign::Left,
            );
        }

        let mut list_y = inner.y + 52.0;
        if let Some(err) = insp.error.as_deref().filter(|s| !s.is_empty()) {
            let max_err = ((inner.w - 20.0) / cw).floor().max(12.0) as usize;
            let err_lines = super::help::wrap_text(err, max_err);
            let banner_y = if insp.event.is_some() || !insp.summary.is_empty() {
                inner.y + 48.0
            } else {
                inner.y + 4.0
            };
            let banner_h = (err_lines.len().max(1) as f32 * 18.0 + 12.0).min(inner.h - 48.0);
            let banner = Rect::new(inner.x, banner_y, inner.w, banner_h);
            dl.panel(
                banner,
                theme.tint_surface(theme.accent.alert, 0.14),
                theme.accent.alert,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.none,
            );
            for (i, line) in err_lines.iter().enumerate() {
                let ly = banner.y + 6.0 + i as f32 * 18.0;
                if ly + 18.0 > banner.bottom() {
                    break;
                }
                dl.text(
                    Rect::new(banner.x + 10.0, ly, banner.w - 20.0, 18.0),
                    line.as_str(),
                    theme.font.small,
                    true,
                    theme.accent.alert,
                    TextAlign::Left,
                );
            }
            list_y = banner.bottom() + 8.0;
        }
        let list_h = (inner.bottom() - 26.0 - list_y).max(24.0);
        let list_rect = Rect::new(inner.x, list_y, inner.w, list_h);
        let row_h = 24.0;
        let total = insp.sources.len();
        let visible = (list_rect.h / row_h).floor().max(1.0) as usize;
        let overflows = total > visible;
        let row_w = if overflows {
            (list_rect.w - SCROLLBAR_RESERVE_PX).max(60.0)
        } else {
            list_rect.w
        };
        let first = insp.scroll_offset.map_or_else(
            || centered_window_start(insp.selected, total, visible),
            |off| off.min(total.saturating_sub(visible)),
        );

        dl.with_clip(list_rect, |dl| {
            for (vis_idx, (i, src)) in insp
                .sources
                .iter()
                .enumerate()
                .skip(first)
                .take(visible)
                .enumerate()
            {
                let y = list_rect.y + vis_idx as f32 * row_h;
                let r = Rect::new(list_rect.x, y, row_w, row_h - 2.0);
                dl.push_hit_rect(r, HitTarget::Overlay(OverlayHit::Row(i)));
                let sel = i == insp.selected;
                let (row_bg, row_border, row_fg) = theme.row_colors(sel, false);
                if sel {
                    dl.panel(
                        r,
                        row_bg,
                        row_border,
                        theme.radii.badge,
                        theme.stroke.hairline,
                        theme.glow.subtle,
                    );
                }
                let indent = "  ".repeat(src.depth.min(6));
                let line = format!(
                    "{}{} {}  ({})  ·  step {}  →  {}",
                    if sel { "› " } else { "  " },
                    indent,
                    src.name,
                    src.role,
                    src.step + 1,
                    src.value
                );
                let max_line = ((r.w - 16.0) / cw).floor().max(10.0) as usize;
                dl.text(
                    r.inset(8.0, 0.0),
                    trim_label(&line, max_line),
                    theme.font.small,
                    sel,
                    if sel { row_fg } else { theme.text.primary },
                    TextAlign::Left,
                );
            }
            if overflows {
                draw_vertical_scrollbar(
                    dl,
                    list_rect,
                    first as f32,
                    visible as f32,
                    total as f32,
                    theme.accent.modulation,
                    theme,
                );
            }
        });

        let footer_rect = Rect::new(inner.x, inner.bottom() - 20.0, inner.w, 20.0);
        let count_w = if overflows {
            let count = format!("{}/{total}", (insp.selected + 1).min(total));
            let w = (count.chars().count() as f32 * theme.char_width(theme.font.small)
                + theme.space.sm)
                .min(footer_rect.w * 0.30);
            dl.text(
                footer_rect,
                count,
                theme.font.small,
                false,
                theme.text.muted,
                TextAlign::Right,
            );
            w
        } else {
            0.0
        };
        let (hint_rect, _) = footer_rect.split_right(count_w);
        draw_footer_hints(dl, hint_rect, &insp.hints, theme);
    });
}

pub(super) struct InspectText<'a> {
    pub lines: &'a [String],
    pub scroll: usize,
    pub viewport: InspectionViewport,
    pub hints: &'a [(String, String)],
}

struct InspectGeometry {
    row_h: f32,
    body_h: f32,
    visible: usize,
    footer: Rect,
    viewport: InspectionViewport,
}

impl InspectGeometry {
    fn new(inner: Rect, theme: &Theme) -> Self {
        let row_h = theme.line_height(theme.font.small) + theme.space.xs;
        let footer_h = if inner.h >= row_h + theme.space.xs + theme.space.pill_h {
            theme.space.pill_h
        } else {
            0.0
        };
        let (body, footer) = inner.split_bottom(footer_h);
        let body_h = (body.h - theme.space.xs).max(row_h);
        let visible = (body_h / row_h).floor() as usize;
        let columns = theme.fit_chars(
            inner.w - theme.space.xs - SCROLLBAR_RESERVE_PX,
            theme.font.small,
        );
        Self {
            row_h,
            body_h,
            visible,
            footer,
            viewport: InspectionViewport::new(columns, visible),
        }
    }
}

pub(super) fn inspection_rect(viewport: Rect, theme: &Theme) -> Rect {
    super::centered(viewport, 820.0, 540.0, theme)
}

pub(crate) fn inspection_viewport(app: &cadence_app::App, viewport: Rect) -> InspectionViewport {
    let config = app.config();
    let ui = crate::metrics::UiMetrics::for_family(viewport, config.ui_scale, config.font_family);
    let theme = Theme::from_id(config.theme).with_font_tokens(ui.font);
    let sheet = OverlaySheet::measure(inspection_rect(viewport, &theme), &theme);
    InspectGeometry::new(sheet.body, &theme).viewport
}

pub(super) fn draw_inspect(
    dl: &mut DisplayList,
    rect: Rect,
    title: &str,
    text: InspectText<'_>,
    allow_sample_reload: bool,
    theme: &Theme,
) {
    let inner = OverlaySheet::open(dl, rect, title, theme.accent.routing, theme).body;
    dl.with_clip(inner, |dl| {
        let InspectGeometry {
            row_h,
            body_h,
            visible,
            footer,
            viewport,
        } = InspectGeometry::new(inner, theme);
        let (wrapped, start) = viewport.window(text.lines, text.viewport, text.scroll);
        let end = (start + visible).min(wrapped.len());
        let overflows = wrapped.len() > visible;
        let text_w = if overflows {
            (inner.w - SCROLLBAR_RESERVE_PX).max(40.0)
        } else {
            inner.w
        };
        for (i, line) in wrapped[start..end].iter().enumerate() {
            dl.text(
                Rect::new(inner.x, inner.y + i as f32 * row_h, text_w, row_h),
                line.as_str(),
                theme.font.small,
                false,
                theme.text.primary,
                TextAlign::Left,
            );
        }
        if overflows {
            draw_vertical_scrollbar(
                dl,
                Rect::new(inner.x, inner.y, inner.w, body_h),
                start as f32,
                visible as f32,
                wrapped.len() as f32,
                theme.accent.routing,
                theme,
            );
        }
        let counter = format!("lines {}–{} / {}", start + 1, end, wrapped.len());
        let counter_w = if !wrapped.is_empty() && !footer.is_empty() {
            let w = (counter.chars().count() as f32 * theme.char_width(theme.font.small)
                + theme.space.sm)
                .min(footer.w * 0.40);
            let (_, right) = footer.split_right(w);
            dl.text(
                right,
                counter,
                theme.font.small,
                false,
                theme.text.muted,
                TextAlign::Right,
            );
            w
        } else {
            0.0
        };
        let (left_footer, _) = footer.split_right(counter_w);
        if !text.hints.is_empty() {
            draw_footer_hints(dl, left_footer, text.hints, theme);
        } else if allow_sample_reload
            && !left_footer.is_empty()
            && theme.fit_chars(left_footer.w, theme.font.small) >= "Sample inventory".len()
        {
            dl.text(
                left_footer,
                "Sample inventory",
                theme.font.small,
                true,
                theme.text.secondary,
                TextAlign::Left,
            );
        }
    });
}

/// Dedicated translucent GPU Jam drawer anchored above the footer while in Jam mode:
/// displays `1..0` sections, `q..p` lanes, and a live 13-key piano keyboard (`z..m ,` + black keys)
/// that responds cleanly to narrow viewports without ever overflowing.
pub fn draw_jam_hud(
    dl: &mut DisplayList,
    viewport: Rect,
    footer_h: f32,
    jam: &JamHudView,
    theme: &Theme,
) {
    let narrow = viewport.w < 552.0;
    let margin = if narrow { 8.0 } else { 16.0 };
    let max_w = (viewport.w - margin * 2.0).max(0.0).min(viewport.w);
    if max_w < 140.0 || viewport.h < footer_h + 76.0 {
        return;
    }
    let w = max_w.min(1140.0);
    let h = 122.0_f32.min((viewport.h - footer_h - 16.0).max(68.0));
    let rect = Rect::new(
        viewport.x + (viewport.w - w) * 0.5,
        (viewport.bottom() - footer_h - h - 8.0).max(viewport.y + 4.0),
        w,
        h,
    );
    let pad_x = if w < 460.0 { 8.0 } else { 12.0 };
    let shell = CardShell::stage_glass(theme.radii.panel + 1.0, pad_x, 8.0)
        .with_border(theme.focus_ring(theme.accent.jam));

    let inner = shell.draw_sheet(dl, rect, theme);
    dl.push_hit_rect(rect, HitTarget::Overlay(OverlayHit::Card));

    dl.with_clip(inner, |dl| {
        // Responsive keyboard sizing & shedding so narrow viewports stay clean and never overflow.
        let (left, kb_area) = if inner.w >= 520.0 {
            let (l, kb) = inner.split_right(308.0);
            (Rect::new(l.x, l.y, (l.w - 14.0).max(0.0), l.h), Some(kb))
        } else if inner.w >= 380.0 {
            let kb_w = (inner.w * 0.44).clamp(168.0, 240.0);
            let (l, kb) = inner.split_right(kb_w);
            (Rect::new(l.x, l.y, (l.w - 10.0).max(0.0), l.h), Some(kb))
        } else {
            (inner, None)
        };

        // Header row inside Jam HUD.
        let (hdr, rows) = left.split_top(20.0);
        let bank_suffix = if jam.bank_count > 1 {
            format!("  ·  Bank {}/{}", jam.bank + 1, jam.bank_count)
        } else {
            String::new()
        };
        let hdr_text = format!(
            "JAM SURFACE  ·  {}  ·  Octave {}{bank_suffix}",
            jam.rack_name, jam.octave
        );
        let max_hdr = (hdr.w / theme.char_width(theme.font.small))
            .floor()
            .max(8.0) as usize;
        dl.text(
            hdr,
            trim_label(&hdr_text, max_hdr),
            theme.font.small,
            true,
            theme.accent.jam,
            TextAlign::Left,
        );

        // Row 1: Sections (1..0).
        let (sec_row, lane_row) = rows.split_top((rows.h * 0.5).clamp(24.0, 38.0));
        let cw = theme.char_width(theme.font.caption);
        let mut sx = sec_row.x;
        let sec_pill_h = 24.0_f32.min((sec_row.h - 4.0).max(16.0));
        let sec_pill_y = sec_row.y + (sec_row.h - sec_pill_h) * 0.5;
        for (k, name, active, queued) in &jam.sections {
            let lbl = format!("{k} {}", trim_label(name, 9));
            let pw = lbl.chars().count() as f32 * cw + 14.0;
            if sx + pw > sec_row.right() {
                break;
            }
            let r = Rect::new(sx, sec_pill_y, pw, sec_pill_h);
            dl.push_hit_rect(r, HitTarget::Overlay(OverlayHit::JamKey(*k)));
            let (bg, border, fg, glow) = if *queued {
                let (bg, border, fg) = theme.pill_colors(theme.accent.warning_key, true);
                (bg, border, fg, 0.38)
            } else if *active {
                let (bg, border, fg) = theme.pill_colors(theme.accent.playhead, true);
                (bg, border, fg, 0.26)
            } else {
                (
                    theme.surface.recessed,
                    theme.border.hairline,
                    theme.text.secondary,
                    0.0,
                )
            };
            dl.panel(
                r,
                bg,
                border,
                theme.radii.badge,
                theme.stroke.hairline,
                glow,
            );
            if *active || *queued {
                draw_glass_top_sheen(dl, r, 3.0, theme.glass.highlight);
            }
            dl.text(
                r.inset(5.0, 0.0),
                lbl,
                theme.font.caption,
                *active || *queued,
                fg,
                TextAlign::Left,
            );
            sx += pw + 5.0;
        }

        // Row 2: Lanes (q..p).
        let mut lx = lane_row.x;
        let lane_pill_h = 26.0_f32.min((lane_row.h - 4.0).max(16.0));
        let lane_pill_y = lane_row.y + (lane_row.h - lane_pill_h) * 0.5;
        for lane in &jam.lanes {
            let col = theme.track_color(lane.lane_index);
            let tag = if lane.overriding {
                " LIVE"
            } else if lane.muted {
                " M"
            } else if lane.solo {
                " S"
            } else {
                ""
            };
            let lbl = format!("{} {}{tag}", lane.key, trim_label(&lane.name, 8));
            let pw = lbl.chars().count() as f32 * cw + 14.0;
            if lx + pw > lane_row.right() {
                break;
            }
            let r = Rect::new(lx, lane_pill_y, pw, lane_pill_h);
            dl.push_hit_rect(r, HitTarget::Overlay(OverlayHit::JamKey(lane.key)));
            let (bg, border, fg) = if lane.overriding {
                theme.pill_colors(theme.accent.override_bar, true)
            } else if lane.focused {
                theme.pill_colors(col, true)
            } else {
                (
                    theme.surface.recessed,
                    theme.border.subtle,
                    if lane.muted {
                        theme.text.muted
                    } else {
                        theme.text.secondary
                    },
                )
            };
            dl.panel(
                r,
                bg,
                border,
                theme.radii.badge,
                if lane.focused || lane.overriding {
                    theme.stroke.focus
                } else {
                    theme.stroke.hairline
                },
                if lane.overriding {
                    0.35
                } else if lane.focused {
                    0.18
                } else {
                    0.0
                },
            );
            if lane.focused || lane.overriding {
                draw_glass_top_sheen(dl, r, 3.0, theme.glass.highlight);
            }
            dl.text(
                r.inset(5.0, 0.0),
                lbl,
                theme.font.caption,
                lane.focused || lane.overriding,
                fg,
                TextAlign::Left,
            );
            lx += pw + 5.0;
        }

        // Right side: Interactive GPU piano keyboard projected from `JamHudView::keys`.
        if let Some(kb_area) = kb_area {
            let white_count = jam.keys.iter().filter(|k| !k.is_black).count().max(1);
            let gap = 2.0_f32;
            let ww = ((kb_area.w - white_count.saturating_sub(1) as f32 * gap)
                / white_count as f32)
                .max(8.0);
            for (i, key) in jam.keys.iter().filter(|k| !k.is_black).enumerate() {
                let held = key.held;
                let kr = Rect::new(
                    kb_area.x + i as f32 * (ww + gap),
                    kb_area.y + 4.0,
                    ww,
                    (kb_area.h - 6.0).max(16.0),
                );
                dl.push_hit_rect(kr, HitTarget::Overlay(OverlayHit::JamKey(key.key)));
                let (top_c, bot_c) = if held {
                    (
                        theme.lit_accent(theme.accent.playhead, 0.22),
                        theme.dimmed(theme.accent.playhead, theme.opacity.strong),
                    )
                } else {
                    (theme.surface.elevated, theme.surface.recessed)
                };
                dl.quad_full(
                    kr,
                    QuadStyle::gradient(top_c, bot_c)
                        .with_radius(theme.radii.badge)
                        .with_border(
                            if held {
                                theme.accent.playhead
                            } else {
                                theme.border.hairline
                            },
                            theme.stroke.hairline,
                        )
                        .with_emissive(if held { 0.65 } else { 0.0 }),
                );
                dl.text(
                    Rect::new(kr.x, kr.bottom() - 20.0, kr.w, 18.0),
                    key.key.to_string(),
                    theme.font.small,
                    true,
                    if held {
                        theme.text.inverted
                    } else {
                        theme.text.secondary
                    },
                    TextAlign::Center,
                );
            }
            let bw = ww * 0.64;
            let bh = ((kb_area.h - 6.0) * 0.56).max(12.0);
            let mut whites_seen = 0usize;
            for key in &jam.keys {
                if !key.is_black {
                    whites_seen += 1;
                    continue;
                }
                let held = key.held;
                let pos = (whites_seen as f32 - 0.32).max(0.0);
                let bx = kb_area.x + pos * (ww + gap);
                let kr = Rect::new(bx, kb_area.y + 4.0, bw, bh);
                dl.push_hit_rect(kr, HitTarget::Overlay(OverlayHit::JamKey(key.key)));
                let (top_c, bot_c, border_c, label_c) = if held {
                    (
                        theme.lit_accent(theme.accent.focus, 0.18),
                        theme.shaded_accent(theme.accent.focus, 0.86),
                        theme.accent.focus,
                        theme.text.inverted,
                    )
                } else if theme.is_light() {
                    (
                        theme.text.secondary,
                        theme.text.primary,
                        theme.text.primary,
                        theme.text.inverted,
                    )
                } else {
                    (
                        theme.surface.recessed,
                        theme.surface.canvas,
                        theme.border.subtle,
                        theme.text.muted,
                    )
                };
                dl.quad_full(
                    kr,
                    QuadStyle::gradient(top_c, bot_c)
                        .with_radius(theme.radii.badge)
                        .with_border(border_c, theme.stroke.hairline)
                        .with_emissive(if held { 0.70 } else { 0.0 }),
                );
                dl.text(
                    Rect::new(kr.x, kr.bottom() - 18.0, kr.w, 16.0),
                    key.key.to_string(),
                    theme.font.caption,
                    true,
                    label_c,
                    TextAlign::Center,
                );
            }
        }
    });
}

/// Floating lane-layer HUD popup shown whenever `Alt+q..p` (or Jam `q..p`) opens a lane's part picker.
pub fn draw_lane_layer_hud(
    dl: &mut DisplayList,
    viewport: Rect,
    bottom_offset: f32,
    layer: &LaneLayerView,
    theme: &Theme,
) {
    let margin = if viewport.w < 488.0 { 8.0 } else { 24.0 };
    let max_w = (viewport.w - margin * 2.0).max(0.0).min(viewport.w);
    if max_w < 140.0 || viewport.h < bottom_offset + 64.0 {
        return;
    }
    let w = max_w.min(880.0);
    let h = 82.0_f32.min((viewport.h - bottom_offset - 16.0).max(58.0));
    let rect = Rect::new(
        viewport.x + (viewport.w - w) * 0.5,
        (viewport.bottom() - bottom_offset - h - 10.0).max(viewport.y + 4.0),
        w,
        h,
    );
    let lane_col = theme.track_color(layer.lane_index);
    let shell = CardShell::stage_glass(theme.radii.panel + 1.0, 12.0, 8.0)
        .with_border(theme.focus_ring(lane_col));

    let inner = shell.draw_sheet(dl, rect, theme);
    dl.push_hit_rect(rect, HitTarget::Overlay(OverlayHit::Card));

    dl.with_clip(inner, |dl| {
        let (hdr, rest) = inner.split_top(20.0);
        let (parts_row, hint_row) = rest.split_top(30.0);

        let cw = theme.char_width(theme.font.small);
        let hdr_text = format!("LANE LAYER  ·  {} ({})", layer.lane_name, layer.key_char);
        dl.text(
            hdr,
            trim_label(&hdr_text, (hdr.w / cw).floor().max(8.0) as usize),
            theme.font.small,
            true,
            lane_col,
            TextAlign::Left,
        );

        let mut px = parts_row.x;
        for (num, name, active, is_ov) in &layer.launches {
            let lbl = format!(
                "{num} {}{}",
                trim_label(name, 14),
                if *is_ov {
                    " ▶ LIVE"
                } else if *active {
                    " ▶"
                } else {
                    ""
                }
            );
            let pw = lbl.chars().count() as f32 * cw + 18.0;
            if px + pw > parts_row.right() {
                break;
            }
            let r = Rect::new(px, parts_row.y + 3.0, pw, 24.0);
            dl.push_hit_rect(r, HitTarget::Overlay(OverlayHit::LaunchPart(*num - 1)));
            let (bg, border, fg, glow) = if *is_ov {
                let (bg, border, fg) = theme.pill_colors(theme.accent.override_bar, true);
                (bg, border, fg, 0.35)
            } else if *active {
                let (bg, border, fg) = theme.pill_colors(theme.accent.playhead, true);
                (bg, border, fg, 0.20)
            } else {
                (
                    theme.surface.recessed,
                    theme.border.hairline,
                    theme.text.primary,
                    0.0,
                )
            };
            dl.panel(
                r,
                bg,
                border,
                theme.radii.badge,
                theme.stroke.hairline,
                glow,
            );
            if *is_ov || *active {
                draw_glass_top_sheen(dl, r, 3.0, theme.glass.highlight);
            }
            dl.text(
                r.inset(6.0, 0.0),
                lbl,
                theme.font.small,
                *is_ov || *active,
                fg,
                TextAlign::Left,
            );
            px += pw + 6.0;
        }

        let hint_text = if layer.overriding {
            "Live override"
        } else {
            "Following score"
        };
        let hint_max = (hint_row.w / theme.char_width(theme.font.caption))
            .floor()
            .max(10.0) as usize;
        dl.text(
            hint_row,
            trim_label(hint_text, hint_max),
            theme.font.caption,
            false,
            theme.text.muted,
            TextAlign::Left,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jam_hud_renders_tab_bank_only_when_multiple_banks_exist() {
        let theme = Theme::cadence_dark();
        let viewport = Rect::new(0.0, 0.0, 1440.0, 860.0);

        let single_bank = JamHudView {
            rack_name: "Anthem Lead".into(),
            octave: 4,
            bank: 0,
            bank_count: 1,
            keys: vec![],
            sections: vec![('1', "Intro".into(), true, false)],
            lanes: vec![cadence_app::view::JamLaneView {
                key: 'q',
                name: "Lead".into(),
                lane_index: 0,
                focused: true,
                overriding: false,
                muted: false,
                solo: false,
            }],
        };
        let mut dl_single = DisplayList::new(1440.0, 860.0, 1.0);
        draw_jam_hud(&mut dl_single, viewport, 56.0, &single_bank, &theme);
        assert!(
            !dl_single
                .base
                .texts
                .iter()
                .any(|t| t.text.contains("Tab bank")),
            "Single-bank Jam HUD must not show Tab bank"
        );

        let multi_bank = JamHudView {
            bank: 1,
            bank_count: 2,
            ..single_bank
        };
        let mut dl_multi = DisplayList::new(1440.0, 860.0, 1.0);
        draw_jam_hud(&mut dl_multi, viewport, 56.0, &multi_bank, &theme);
        assert!(
            dl_multi
                .base
                .texts
                .iter()
                .any(|t| t.text.contains("Bank 2/2") && !t.text.contains("Tab bank")),
            "Multi-bank Jam HUD must surface the selected bank without a shortcut legend"
        );
    }

    #[test]
    fn draw_inspect_word_wraps_long_lines_preserves_indent_and_clamps_scroll() {
        let theme = Theme::cadence_dark();
        let rect = Rect::new(40.0, 40.0, 380.0, 260.0);
        let lines = vec![
            "{".to_string(),
            "  \"asset_path\": \"/studio/projects/afterglow/factory-samples/tr-808/vintage_kick_long_name.wav\",".to_string(),
            "  \"summary\": \"This long inspection description wraps across multiple lines without abrupt truncation on narrow panes.\"".to_string(),
            "}".to_string(),
        ];

        let mut dl = DisplayList::new(600.0, 400.0, 1.0);
        draw_inspect(
            &mut dl,
            rect,
            "ASSETS · paths / readiness",
            InspectText {
                lines: &lines,
                scroll: 0,
                viewport: InspectionViewport::default(),
                hints: &[],
            },
            true,
            &theme,
        );
        assert_eq!(dl.current_clip(), dl.viewport);

        let body_lines: Vec<&str> = dl
            .base
            .texts
            .iter()
            .filter(|t| t.rect.y > rect.y + 30.0 && t.rect.y < rect.bottom() - 32.0)
            .map(|t| t.text.as_str())
            .collect();
        assert!(
            body_lines.len() > lines.len(),
            "long inspect lines must wrap into multiple visual rows, got: {body_lines:?}"
        );
        let joined = body_lines.join(" ");
        assert!(
            joined.contains("vintage_kick_long_name.wav")
                && joined.contains("narrow panes."),
            "wrapped inspect output must preserve trailing path/sentence tails, got: {body_lines:?}"
        );
        assert!(
            body_lines
                .iter()
                .any(|l| l.starts_with("  ") && l.contains("\"asset_path\"")),
            "wrapped JSON lines must preserve leading indentation, got: {body_lines:?}"
        );

        // Overscrolling clamps cleanly without panicking and keeps clip stack balanced.
        let mut dl_scrolled = DisplayList::new(600.0, 400.0, 1.0);
        draw_inspect(
            &mut dl_scrolled,
            rect,
            "INSPECT · definitions",
            InspectText {
                lines: &lines,
                scroll: 999,
                viewport: InspectionViewport::default(),
                hints: &[],
            },
            false,
            &theme,
        );
        assert_eq!(dl_scrolled.current_clip(), dl_scrolled.viewport);
        assert!(dl_scrolled.base.texts.iter().any(|t| t.text == "}"));
    }

    #[test]
    fn inspect_keys_wheel_and_custom_capture_reach_the_same_final_row() {
        use crate::layout::apply_pane_metrics;
        use crate::metrics::UiMetrics;
        use cadence_app::pointer::SheetOp;
        use cadence_app::view::{OverlayView, ThemeId};
        use cadence_app::App;
        use cadence_core::material::Project;

        let compact = Rect::new(0., 0., 372., 260.);
        let wide = Rect::new(0., 0., 650., 310.);
        for (scale, theme_id) in [
            (0.85, ThemeId::CadenceDark),
            (1.0, ThemeId::StudioLight),
            (1.5, ThemeId::CadenceDark),
        ] {
            let mut app = App::new_in_memory(Project::demo(), "inspect.json".into()).unwrap();
            app.apply_config(cadence_core::config::UserConfig {
                theme: theme_id,
                ui_scale: scale,
                ..Default::default()
            })
            .unwrap();
            app.view(cadence_app::ViewOp::SelectNode { node: 4 })
                .unwrap();
            app.studio(cadence_app::StudioCommand::OpenPalette).unwrap();
            app.press_keys([cadence_app::KeyStep::text("Inspect Node Dependencies")])
                .unwrap();
            app.press_keys(["Enter"]).unwrap();
            let frame = |app: &App| app.frame_view(&Default::default(), "test").overlay.unwrap();
            let offset = |app: &App| {
                let OverlayView::Inspect { scroll, .. } = frame(app) else {
                    panic!()
                };
                scroll
            };
            let assert_tail = |app: &App, viewport: Rect| {
                let view = frame(app);
                let ui = UiMetrics::for_family(viewport, scale, app.config().font_family);
                let theme = Theme::from_id(theme_id).with_font_tokens(ui.font);
                let mut dl = DisplayList::new(viewport.w, viewport.h, 1.);
                crate::overlays::draw_overlay(&mut dl, viewport, None, &view, &ui, 1., &theme);
                let OverlayView::Inspect { lines, .. } = view else {
                    panic!()
                };
                let tail = lines.last().unwrap().split_whitespace().last().unwrap();
                let body = OverlaySheet::measure(inspection_rect(viewport, &theme), &theme).body;
                let footer = InspectGeometry::new(body, &theme).footer;
                let last = dl
                    .base
                    .texts
                    .iter()
                    .rev()
                    .find(|text| text.rect.y < footer.y)
                    .unwrap();
                assert!(
                    last.text.ends_with(tail),
                    "missing {tail} in {:?}",
                    last.text
                );
            };

            apply_pane_metrics(&mut app, compact);
            app.press_keys(["End"]).unwrap();
            let end = offset(&app);
            assert!(end > 0);
            assert_tail(&app, compact);
            assert_tail(&app, wide);
            assert_eq!(offset(&app), end);
            app.press_keys(["Up"]).unwrap();
            assert_eq!(offset(&app), end - 1);
            app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::Scroll(1)))
                .unwrap();
            assert_eq!(offset(&app), end);
            app.press_keys(["0"]).unwrap();
            assert_eq!(offset(&app), 0);
            app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::Scroll(1000)))
                .unwrap();
            assert_eq!(offset(&app), end);
            apply_pane_metrics(&mut app, wide);
            assert_tail(&app, wide);
            apply_pane_metrics(&mut app, compact);
            assert_eq!(offset(&app), end);
        }
    }

    #[test]
    fn lane_layer_hud_shows_live_override_and_clickable_parts() {
        let theme = Theme::cadence_dark();
        let viewport = Rect::new(0.0, 0.0, 1280.0, 760.0);
        let layer = LaneLayerView {
            lane_index: 0,
            lane_name: "Lead".into(),
            key_char: 'q',
            overriding: true,
            launches: vec![(1, "Lead A".into(), true, true)],
        };
        let mut dl = DisplayList::new(1280.0, 760.0, 1.0);
        draw_lane_layer_hud(&mut dl, viewport, 56.0, &layer, &theme);
        assert_eq!(dl.current_clip(), dl.viewport);
        assert!(dl.base.texts.iter().any(|t| t.text == "Live override"));
        assert!(dl
            .hits()
            .find_target(HitTarget::Overlay(OverlayHit::LaunchPart(0)))
            .is_some());
    }

    #[test]
    fn jam_hud_narrow_viewports_never_overflow_and_shed_keyboard_cleanly() {
        let theme = Theme::cadence_dark();
        let jam = JamHudView {
            rack_name: "Anthem Synth Lead".into(),
            octave: 4,
            bank: 0,
            bank_count: 2,
            keys: vec![
                cadence_app::view::JamKeyView {
                    key: 'z',
                    midi: 60,
                    is_black: false,
                    held: true,
                },
                cadence_app::view::JamKeyView {
                    key: 'c',
                    midi: 64,
                    is_black: false,
                    held: true,
                },
                cadence_app::view::JamKeyView {
                    key: ',',
                    midi: 72,
                    is_black: false,
                    held: false,
                },
            ],
            sections: vec![('1', "Intro".into(), true, false)],
            lanes: vec![cadence_app::view::JamLaneView {
                key: 'q',
                name: "Lead".into(),
                lane_index: 0,
                focused: true,
                overriding: false,
                muted: false,
                solo: false,
            }],
        };

        for vw in [340.0_f32, 460.0_f32, 550.0_f32] {
            let viewport = Rect::new(0.0, 0.0, vw, 640.0);
            let mut dl = DisplayList::new(vw, 640.0, 1.0);
            draw_jam_hud(&mut dl, viewport, 56.0, &jam, &theme);
            assert_eq!(dl.current_clip(), dl.viewport);
            assert!(
                !dl.base.quads.is_empty(),
                "Jam HUD should still render cleanly at width {vw}"
            );
            // Primary card quad must remain strictly inside the viewport bounds (shadow expand <= 2px).
            for q in &dl.base.quads {
                assert!(
                    q.rect[0] >= -3.0 && q.rect[0] + q.rect[2] <= vw + 3.0,
                    "Jam HUD quad {:?} overflowed viewport width {vw}",
                    q.rect
                );
            }
        }

        // Ultra-narrow (< 380 inner) sheds piano keys cleanly while keeping section/lane controls.
        let mut dl_tiny = DisplayList::new(340.0, 640.0, 1.0);
        draw_jam_hud(
            &mut dl_tiny,
            Rect::new(0.0, 0.0, 340.0, 640.0),
            56.0,
            &jam,
            &theme,
        );
        assert!(dl_tiny.base.texts.iter().any(|t| t.text.contains("Intro")));
        assert!(!dl_tiny.base.texts.iter().any(|t| t.text == ","));
    }

    #[test]
    fn event_inspection_scrolls_selected_source_into_view_with_scrollbar() {
        use cadence_app::EventSourceView;

        let theme = Theme::cadence_dark();
        let sources: Vec<EventSourceView> = (0..22)
            .map(|i| EventSourceView {
                node: i as u64 + 1,
                name: format!("Node_{i:02}"),
                kind: "Notes".into(),
                role: "Transform".into(),
                step: i,
                period: 16,
                value: format!("C{}", 3 + (i % 3)),
                depth: i % 3,
            })
            .collect();
        let insp = EventInspectionView {
            event: None,
            event_note_name: None,
            summary: vec!["Deep derivation graph".into()],
            sources,
            selected: 18,
            scroll_offset: None,
            error: None,
            hints: Vec::new(),
        };
        let rect = Rect::new(20.0, 20.0, 620.0, 260.0);
        let mut dl = DisplayList::new(700.0, 340.0, 1.0);
        dl.begin_overlay();
        draw_event_inspection(&mut dl, rect, &insp, &theme);
        assert_eq!(dl.current_clip(), dl.viewport);

        let texts: Vec<&str> = dl.overlay.texts.iter().map(|t| t.text.as_str()).collect();
        assert!(
            texts.iter().any(|t| t.contains("Node_18")),
            "deep selected source Node_18 must be scrolled into view, got: {texts:?}"
        );
        assert!(
            texts.contains(&"19/22"),
            "overflowing EventInspection must display position count 19/22, got: {texts:?}"
        );
        let expected_track = theme.meter.track_bg.to_linear();
        let expected_thumb = theme
            .dimmed(theme.accent.modulation, theme.opacity.prominent)
            .to_linear();
        assert!(
            dl.overlay
                .quads
                .iter()
                .any(|q| (q.rect[2] - 3.5).abs() < 0.01 && q.color_top == expected_track),
            "overflowing EventInspection must emit vertical scrollbar track"
        );
        assert!(
            dl.overlay
                .quads
                .iter()
                .any(|q| (q.rect[2] - 3.5).abs() < 0.01 && q.color_top == expected_thumb),
            "overflowing EventInspection must emit vertical scrollbar thumb"
        );

        let err_insp = EventInspectionView {
            event: None,
            event_note_name: None,
            summary: Vec::new(),
            sources: Vec::new(),
            selected: 0,
            scroll_offset: None,
            error: Some("Selected event is no longer present".into()),
            hints: Vec::new(),
        };
        let mut dl_err = DisplayList::new(700.0, 340.0, 1.0);
        dl_err.begin_overlay();
        draw_event_inspection(&mut dl_err, rect, &err_insp, &theme);
        assert!(
            dl_err
                .overlay
                .texts
                .iter()
                .any(|t| t.text.contains("no longer present")),
            "EventInspection error banner must render when error is present"
        );
    }
}
