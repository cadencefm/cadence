//! GPU Object decks (Placement, Lane, Channel): grouped property bars, control warning banner,
//! and live preview.
use crate::chrome::{draw_deck_frame, DeckFrameSpec};
use crate::display::{trim_label, DisplayList, Rect, TextAlign};
use crate::hit::{EffectHit, HitTarget, ObjectHit, RackHit};
use crate::theme::{Color, Theme};
use crate::widgets::primitives::draw_dashed_rect_outline;
use crate::widgets::CardShell;
use cadence_app::view::{
    ControlDriverPillKind, ControlView, ObjectDeckView, ObjectPreviewView, UiModeKind,
};

const OBJECT_PREVIEW_MIN_WIDTH: f32 = 640.0;
const OBJECT_PREVIEW_GUTTER: f32 = 10.0;
const CONTROL_SCROLLBAR_GUTTER: f32 = 8.0;
const CONTROL_SCROLLBAR_WIDTH: f32 = 3.5;

pub fn draw_object(
    dl: &mut DisplayList,
    area: Rect,
    view: &ObjectDeckView,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    let accent = if !view.warnings.is_empty() {
        theme.badges.warning
    } else {
        theme.accent.focus
    };
    let inner = draw_deck_frame(
        dl,
        area,
        &DeckFrameSpec {
            title: &view.title,
            right_badge: Some(view.kind.label()),
            accent,
            focused,
            mode,
        },
        theme,
    );
    if inner.w < 120.0 || inner.h < 48.0 {
        return;
    }
    dl.with_clip(inner, |dl| {
        let body = if !view.warnings.is_empty() && inner.h >= 72.0 {
            let two_lines = view.warnings.len() > 1 && inner.h >= 180.0;
            let banner_h = if two_lines { 40.0 } else { 24.0 };
            let (banner, rest) = inner.split_top(banner_h);
            draw_warnings_banner(dl, banner, &view.warnings, two_lines, theme);
            let (_, body) = rest.split_top(6.0_f32.min(rest.h));
            body
        } else {
            inner
        };

        if let Some(preview) = view
            .preview
            .as_ref()
            .filter(|_| body.w >= OBJECT_PREVIEW_MIN_WIDTH)
        {
            let left_w = ((body.w - OBJECT_PREVIEW_GUTTER) * 0.52).floor();
            let (left_rect, rest) = body.split_left(left_w);
            let (_gutter, right_rect) = rest.split_left(OBJECT_PREVIEW_GUTTER);
            draw_control_list_with_max_cols(
                dl,
                left_rect,
                &view.controls,
                view.control_cursor,
                1,
                ControlHitDomain::Object,
                theme,
            );
            draw_object_preview(dl, right_rect, preview, theme);
        } else {
            draw_control_list_for(
                dl,
                body,
                &view.controls,
                view.control_cursor,
                ControlHitDomain::Object,
                theme,
            );
        }
    });
}

fn draw_warnings_banner(
    dl: &mut DisplayList,
    area: Rect,
    warnings: &[String],
    two_lines: bool,
    theme: &Theme,
) {
    if warnings.is_empty() || area.w < 80.0 || area.h < 18.0 {
        return;
    }
    let col = theme.badges.warning;
    let (banner_bg, banner_border, badge_fg) = theme.pill_colors(col, false);
    dl.panel(area, banner_bg, banner_border, theme.radii.badge, 1.0, 0.14);
    let inner = area.inset(6.0, 2.0);
    let badge_font = theme.font.small - 1.0;
    let badge_cw = theme.char_width(badge_font);
    let badge_label = if warnings.len() == 1 {
        "⚠ WARN".to_string()
    } else {
        format!("⚠ {} WARN", warnings.len())
    };
    let badge_w = (badge_label.chars().count() as f32 * badge_cw + 12.0).min(inner.w * 0.35);
    let badge_h = 16.0_f32.min(inner.h);
    let badge_r = Rect::new(
        inner.x,
        inner.y + (inner.h - badge_h) * 0.5,
        badge_w,
        badge_h,
    );
    dl.rounded(
        badge_r,
        theme.translucent_tint(col, 0.92),
        theme.radii.badge,
    );
    dl.text(
        badge_r,
        badge_label,
        badge_font,
        true,
        badge_fg,
        TextAlign::Center,
    );

    let text_x = badge_r.right() + 8.0;
    let text_w = (inner.right() - text_x).max(0.0);
    if text_w < 24.0 {
        return;
    }
    let font = theme.font.small - 0.5;
    let max_c = (text_w / theme.char_width(font)).floor().max(4.0) as usize;
    if two_lines && warnings.len() >= 2 {
        let (line1, line2) = Rect::new(text_x, inner.y, text_w, inner.h).split_top(inner.h * 0.5);
        dl.text(
            line1,
            trim_label(&warnings[0], max_c),
            font,
            false,
            theme.text.primary,
            TextAlign::Left,
        );
        let second = if warnings.len() > 2 {
            format!("{} (+{} more)", warnings[1], warnings.len() - 2)
        } else {
            warnings[1].clone()
        };
        dl.text(
            line2,
            trim_label(&second, max_c),
            font,
            false,
            theme.text.secondary,
            TextAlign::Left,
        );
    } else {
        let msg = if warnings.len() > 1 {
            format!("{} (+{} more)", warnings[0], warnings.len() - 1)
        } else {
            warnings[0].clone()
        };
        dl.text(
            Rect::new(text_x, inner.y, text_w, inner.h),
            trim_label(&msg, max_c),
            font,
            false,
            theme.text.primary,
            TextAlign::Left,
        );
    }
}

fn control_pill_style(kind: ControlDriverPillKind, theme: &Theme) -> (Color, f32) {
    match kind {
        ControlDriverPillKind::Bypassed => (theme.badges.bypass, 0.0),
        ControlDriverPillKind::PointerCount => (theme.badges.pointer, 0.06),
        ControlDriverPillKind::Warning => (theme.badges.warning, 0.22),
        ControlDriverPillKind::Driver => (theme.accent.modulation, 0.08),
    }
}

fn draw_object_preview(
    dl: &mut DisplayList,
    area: Rect,
    preview: &ObjectPreviewView,
    theme: &Theme,
) {
    if area.w < 120.0 || area.h < 44.0 {
        return;
    }
    let mut shell = CardShell::stage_glass(theme.radii.panel, 8.0, 6.0);
    shell.shadow_offset_y = 1.5;
    shell.shadow_expand = 0.5;
    shell.shadow_alpha = 0.12;
    shell.sheen_inset_x = 8.0;
    let content = shell.draw(dl, area, theme);

    dl.with_clip(area.inset(1.0, 1.0), |dl| {
        let header_h = 18.0_f32.min(content.h);
        let (header_row, rest) = content.split_top(header_h);
        let header_font = theme.font.small - 0.5;
        let max_header_c = (header_row.w / theme.char_width(header_font))
            .floor()
            .max(4.0) as usize;
        dl.text(
            Rect::new(
                header_row.x,
                header_row.y,
                header_row.w,
                (header_row.h - 2.0).max(10.0),
            ),
            trim_label(&preview.header, max_header_c),
            header_font,
            true,
            if preview.is_silence {
                theme.text.muted
            } else {
                theme.accent.routing
            },
            TextAlign::Left,
        );
        dl.fill(
            Rect::new(header_row.x, header_row.bottom() - 1.0, header_row.w, 1.0),
            theme.dimmed(theme.border.subtle, 0.78),
        );

        let (_, body) = rest.split_top(4.0_f32.min(rest.h));
        if body.h < 16.0 || body.w < 40.0 {
            return;
        }

        if preview.is_silence {
            let card_w = (body.w - 16.0).clamp(120.0, 280.0).min(body.w);
            let card_h = (body.h - 12.0).clamp(42.0, 80.0).min(body.h);
            let card = Rect::new(
                body.x + (body.w - card_w) * 0.5,
                body.y + (body.h - card_h) * 0.5,
                card_w,
                card_h,
            );
            dl.rounded(
                card,
                theme.dimmed(theme.surface.canvas, 0.85),
                theme.radii.panel,
            );
            draw_dashed_rect_outline(dl, card, 1.2, theme.border.hairline, 5.0, 4.0);
            let card_inner = card.inset(8.0, 5.0);
            let (title_r, hint_r) = card_inner.split_top((card_inner.h * 0.52).max(14.0));
            dl.text(
                title_r,
                "⊘ SILENCE",
                theme.font.body,
                true,
                theme.text.secondary,
                TextAlign::Center,
            );
            if !preview.empty_hint.is_empty() && hint_r.h >= 12.0 {
                let max_c = (hint_r.w / theme.char_width(theme.font.small))
                    .floor()
                    .max(4.0) as usize;
                dl.text(
                    hint_r,
                    trim_label(&preview.empty_hint, max_c),
                    theme.font.small,
                    false,
                    theme.text.muted,
                    TextAlign::Center,
                );
            }
            return;
        }

        let label_col_w = if body.w >= 180.0 { 32.0 } else { 0.0 };
        let (pitch_col, roll_outer) = body.split_left(label_col_w);
        let roll = if label_col_w > 0.0 {
            let (_, r) = roll_outer.split_left(4.0_f32.min(roll_outer.w));
            r
        } else {
            roll_outer
        };

        let lo = preview.min_midi;
        let hi = preview.max_midi.max(lo.saturating_add(1));

        if label_col_w > 0.0 {
            let lbl_font = (theme.font.small - 1.5).max(8.5);
            let lbl_h = 13.0_f32.min(pitch_col.h * 0.5);
            dl.text(
                Rect::new(pitch_col.x, pitch_col.y, pitch_col.w, lbl_h),
                preview.max_note,
                lbl_font,
                false,
                theme.text.muted,
                TextAlign::Right,
            );
            if pitch_col.h >= 64.0 {
                dl.text(
                    Rect::new(
                        pitch_col.x,
                        pitch_col.y + (pitch_col.h - lbl_h) * 0.5,
                        pitch_col.w,
                        lbl_h,
                    ),
                    preview.mid_note,
                    lbl_font,
                    false,
                    theme.dimmed(theme.text.muted, 0.65),
                    TextAlign::Right,
                );
            }
            dl.text(
                Rect::new(
                    pitch_col.x,
                    (pitch_col.bottom() - lbl_h).max(pitch_col.y),
                    pitch_col.w,
                    lbl_h,
                ),
                preview.min_note,
                lbl_font,
                false,
                theme.text.muted,
                TextAlign::Right,
            );
        }

        dl.panel(
            roll,
            theme.dimmed(theme.surface.canvas, 0.84),
            theme.border.subtle,
            theme.radii.badge,
            1.0,
            0.0,
        );

        let plot = roll.inset(1.0, 2.0);
        if plot.w < 12.0 || plot.h < 10.0 {
            return;
        }
        dl.with_clip(roll.inset(1.0, 1.0), |dl| {
            let total_steps = preview.total_steps.max(1);
            let total_f = total_steps as f32;
            let step_to_x = |s: f32| plot.x + (s / total_f) * plot.w;
            let pitch_span = f32::from(hi - lo).max(1.0);
            let note_h = (plot.h / (pitch_span + 1.0)).clamp(3.0, 9.0);
            let usable_h = (plot.h - note_h).max(0.0);

            // Subtle horizontal octave reference hairlines on C notes inside the visible pitch range.
            for midi in lo..=hi {
                if midi.is_multiple_of(12) {
                    let norm_y = 1.0 - f32::from(midi - lo) / pitch_span;
                    let gy = plot.y + norm_y * usable_h + note_h * 0.5;
                    dl.fill(
                        Rect::new(plot.x, gy, plot.w, 1.0),
                        theme.dimmed(theme.grid_line(false), 0.55),
                    );
                }
            }

            // Vertical beat and bar grid lines honoring active time signature.
            let sp_beat = u32::from(preview.steps_per_beat.max(1));
            let sp_bar = u32::from(preview.steps_per_bar.max(1));
            let px_per_beat = plot.w * (sp_beat as f32 / total_f);
            let px_per_bar = plot.w * (sp_bar as f32 / total_f);
            if px_per_beat >= 10.0 {
                let mut step = sp_beat;
                while step < total_steps {
                    if !step.is_multiple_of(sp_bar) {
                        let bx = step_to_x(step as f32);
                        dl.fill(
                            Rect::new(bx, plot.y, 1.0, plot.h),
                            theme.dimmed(theme.grid_line(true), 0.50),
                        );
                    }
                    step += sp_beat;
                }
            }
            if px_per_bar >= 12.0 {
                let mut step = sp_bar;
                while step < total_steps {
                    let bx = step_to_x(step as f32);
                    dl.fill(
                        Rect::new(bx, plot.y, 1.0, plot.h),
                        theme.dimmed(theme.grid_line(true), 0.85),
                    );
                    step += sp_bar;
                }
            }

            if preview.notes.is_empty() {
                let max_c = (plot.w / theme.char_width(theme.font.small))
                    .floor()
                    .max(4.0) as usize;
                dl.text(
                    plot.inset(6.0, 0.0),
                    trim_label(&preview.empty_hint, max_c),
                    theme.font.small,
                    false,
                    theme.text.muted,
                    TextAlign::Center,
                );
            } else {
                let radius = theme.radii.note.min(note_h * 0.45);
                for note in &preview.notes {
                    let x0 = step_to_x(note.step);
                    let gate = note.gate.max(0.25);
                    let x1 = step_to_x((note.step + gate).min(total_f));
                    if x1 <= plot.x || x0 >= plot.right() {
                        continue;
                    }
                    let nw = (x1 - x0).max(3.0).min((plot.right() - x0).max(0.0));
                    if nw <= 0.5 {
                        continue;
                    }
                    let norm_y = 1.0 - f32::from(note.midi.clamp(lo, hi) - lo) / pitch_span;
                    let ny = plot.y + norm_y * usable_h;
                    let nr = Rect::new(x0, ny, nw, note_h);
                    let vel = note.velocity.clamp(0.0, 1.0);
                    let base = if note.local_exception {
                        theme.accent.modulation
                    } else {
                        theme.accent.focus
                    };
                    let sounding = preview
                        .playhead_step
                        .is_some_and(|ph| ph >= note.step && ph <= note.step + gate);
                    let fill = if sounding {
                        theme.dimmed(theme.lit_accent(base, 0.20), 0.96)
                    } else {
                        theme.dimmed(
                            theme.shaded_accent(base, 0.68 + 0.32 * vel),
                            0.44 + 0.52 * vel,
                        )
                    };
                    let glow = if sounding {
                        theme.glow.active_note
                    } else if note.local_exception {
                        0.18
                    } else {
                        0.0
                    };
                    dl.rounded_glow(nr, fill, radius, glow);
                }
            }

            if let Some(ph) = preview.playhead_step {
                if ph.is_finite() && ph >= 0.0 && ph <= total_f {
                    let px = step_to_x(ph).clamp(plot.x, (plot.right() - 1.5).max(plot.x));
                    dl.rounded_glow(
                        Rect::new(px - 0.75, plot.y, 1.5, plot.h),
                        theme.accent.playhead,
                        0.5,
                        theme.glow.playhead,
                    );
                }
            }
        });
    });
}

const CONTROL_LIST_TWO_COL_MIN_WIDTH: f32 = 540.0;
const CONTROL_LIST_TWO_COL_MIN_ENTRIES: usize = 7;

fn control_list_columns(width: f32, total_entries: usize) -> usize {
    if width >= CONTROL_LIST_TWO_COL_MIN_WIDTH && total_entries >= CONTROL_LIST_TWO_COL_MIN_ENTRIES
    {
        2
    } else {
        1
    }
}

/// Target domain for co-emitted `ControlRow(idx)` hits inside [`draw_control_list_for`]
/// and [`crate::widgets::draw_param_pill_strip`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlHitDomain {
    Object,
    Rack,
    Effect,
}

impl ControlHitDomain {
    pub(crate) fn hit_target(self, idx: usize) -> HitTarget {
        match self {
            Self::Object => HitTarget::Object(ObjectHit::ControlRow(idx)),
            Self::Rack => HitTarget::Rack(RackHit::ControlRow(idx)),
            Self::Effect => HitTarget::Effect(EffectHit::ControlRow(idx)),
        }
    }
}

#[cfg(test)]
pub(crate) fn draw_control_list(
    dl: &mut DisplayList,
    area: Rect,
    controls: &[ControlView],
    cursor: usize,
    theme: &Theme,
) {
    draw_control_list_for(dl, area, controls, cursor, ControlHitDomain::Object, theme);
}

/// Draw a keyboard-navigated parameter bar list co-emitting `ControlRow(idx)` for `domain`.
pub(crate) fn draw_control_list_for(
    dl: &mut DisplayList,
    area: Rect,
    controls: &[ControlView],
    cursor: usize,
    domain: ControlHitDomain,
    theme: &Theme,
) {
    draw_control_list_with_max_cols(dl, area, controls, cursor, 2, domain, theme);
}

/// Draw a keyboard-navigated parameter bar list capped to at most `max_cols` columns.
pub(crate) fn draw_control_list_with_max_cols(
    dl: &mut DisplayList,
    area: Rect,
    controls: &[ControlView],
    cursor: usize,
    max_cols: usize,
    domain: ControlHitDomain,
    theme: &Theme,
) {
    if controls.is_empty() {
        dl.text(
            area,
            "No editable controls",
            theme.font.small,
            false,
            theme.text.muted,
            TextAlign::Left,
        );
        return;
    }

    // Build visual entries interleaving module group headers when multiple groups exist.
    #[derive(Clone, Copy)]
    enum RowEntry<'a> {
        Header(&'static str),
        ContHeader(&'static str),
        Control(usize, &'a ControlView),
    }
    let multi_group = controls.windows(2).any(|w| w[0].module != w[1].module);
    let mut entries: Vec<RowEntry<'_>> = Vec::with_capacity(controls.len() + 8);
    let mut last_mod: Option<&'static str> = None;
    let mut selected_entry_idx = 0usize;
    let sel = cursor.min(controls.len() - 1);
    for (idx, ctrl) in controls.iter().enumerate() {
        if multi_group && last_mod != Some(ctrl.module) {
            entries.push(RowEntry::Header(ctrl.module));
            last_mod = Some(ctrl.module);
        }
        if idx == sel {
            selected_entry_idx = entries.len();
        }
        entries.push(RowEntry::Control(idx, ctrl));
    }

    let cols = control_list_columns(area.w, entries.len()).min(max_cols.max(1));
    let mut row_h = 25.0_f32;
    let mut rows_per_col = (area.h / row_h).floor().max(1.0) as usize;
    let padded_total = entries.len() + usize::from(cols == 2 && multi_group);
    if padded_total > rows_per_col * cols {
        let needed = padded_total.div_ceil(cols).max(1);
        let compact = (area.h / needed as f32).floor();
        if compact >= 20.0 {
            row_h = compact.min(25.0);
            rows_per_col = (area.h / row_h).floor().max(1.0) as usize;
        }
    }
    let capacity = rows_per_col * cols;
    let page_step = if cols == 2 && multi_group && capacity > 2 {
        capacity - 1
    } else {
        capacity
    };
    let first = (selected_entry_idx / page_step) * page_step;
    let overflows = entries.len() > page_step && area.w >= 120.0 && area.h >= 24.0;
    let (list_area, scrollbar_area) = if overflows {
        let (list, gutter) = area.split_right(CONTROL_SCROLLBAR_GUTTER);
        (list, Some(gutter))
    } else {
        (area, None)
    };
    let col_gap = 12.0;
    let col_w = (list_area.w - col_gap * (cols - 1) as f32) / cols as f32;

    // Build per-column visual rows so column 2 never begins with an orphaned unheaded group:
    // either pull a small split group whole into column 2 (when it fits cleanly), or insert a
    // clear `GROUP (CONT.)` continuation header at row 0 of column 2.
    let mut placements: Vec<(usize, usize, RowEntry<'_>)> = Vec::with_capacity(capacity);
    if cols == 1 {
        for (row, &entry) in entries.iter().skip(first).take(rows_per_col).enumerate() {
            placements.push((0, row, entry));
        }
    } else {
        let page = &entries[first..entries.len().min(first + capacity)];
        let mut split = page.len().min(rows_per_col);
        let mut cont_header: Option<&'static str> = None;
        if split > 0 && split < page.len() {
            if matches!(page[split - 1], RowEntry::Header(_)) {
                split -= 1;
            } else if multi_group {
                if let RowEntry::Control(_, ctrl) = page[split] {
                    // Try keeping the split group intact in column 1 if it starts after row 0
                    // and pulling it over does not overflow column 1's height.
                    let grp_start = page[..split]
                        .iter()
                        .rposition(|e| matches!(e, RowEntry::Header(_)));
                    if let Some(gs) = grp_start {
                        if gs > 0 && page.len().saturating_sub(gs) <= rows_per_col {
                            split = gs;
                        } else {
                            cont_header = Some(ctrl.module);
                        }
                    } else {
                        cont_header = Some(ctrl.module);
                    }
                }
            }
        }
        for (row, &entry) in page[..split].iter().enumerate() {
            placements.push((0, row, entry));
        }
        let mut col1_row = 0usize;
        if let Some(module) = cont_header {
            if col1_row < rows_per_col {
                placements.push((1, col1_row, RowEntry::ContHeader(module)));
                col1_row += 1;
            }
        }
        for &entry in &page[split..] {
            if col1_row >= rows_per_col {
                break;
            }
            // Never strand a section header on the final line of column 2 with zero controls under it.
            if col1_row + 1 == rows_per_col && matches!(entry, RowEntry::Header(_)) {
                break;
            }
            placements.push((1, col1_row, entry));
            col1_row += 1;
        }
    }

    for (col, row, entry) in placements {
        let x = list_area.x + col as f32 * (col_w + col_gap);
        let y = list_area.y + row as f32 * row_h;
        match entry {
            RowEntry::Header(module) | RowEntry::ContHeader(module) => {
                let is_cont = matches!(entry, RowEntry::ContHeader(_));
                let hr = Rect::new(x, y + 4.0, col_w, row_h - 6.0);
                dl.fill(
                    Rect::new(hr.x, hr.bottom() - 1.0, hr.w, 1.0),
                    theme.dimmed(theme.border.subtle, 0.78),
                );
                let label = if is_cont {
                    format!("{module} (CONT.)")
                } else {
                    module.to_string()
                };
                dl.text(
                    Rect::new(hr.x + 2.0, hr.y, hr.w - 4.0, hr.h - 2.0),
                    label,
                    theme.font.small - 1.0,
                    true,
                    if is_cont {
                        theme.dimmed(theme.accent.routing, 0.85)
                    } else {
                        theme.accent.routing
                    },
                    TextAlign::Left,
                );
            }
            RowEntry::Control(ctrl_idx, ctrl) => {
                let is_pinned = ctrl.pinned;
                let is_bypassed = ctrl.driver_bypassed;
                let r = Rect::new(x, y, col_w, row_h - 3.0);
                dl.push_hit_rect(r, domain.hit_target(ctrl_idx));
                if ctrl.selected {
                    let (row_bg, row_bdr, _) = theme.row_colors(true, false);
                    dl.panel(r, row_bg, row_bdr, theme.radii.badge, 1.2, 0.12);
                } else {
                    dl.rounded(
                        r,
                        theme.dimmed(
                            theme.surface.recessed,
                            if is_bypassed { 0.45 } else { 0.68 },
                        ),
                        theme.radii.badge,
                    );
                }

                // Optional modulation indicator dot.
                if ctrl.controlled {
                    dl.rounded_glow(
                        Rect::new(r.x + 6.0, r.y + r.h * 0.5 - 3.0, 6.0, 6.0),
                        theme.accent.modulation,
                        3.0,
                        0.55,
                    );
                }

                let label_x = r.x + 18.0;
                let label_w = (r.w * 0.36).clamp(90.0, 190.0);
                let val_cw = theme.char_width(theme.font.small);
                let max_c = (label_w / val_cw) as usize;
                dl.text(
                    Rect::new(label_x, r.y, label_w, r.h),
                    trim_label(&ctrl.label, max_c),
                    theme.font.small,
                    ctrl.selected,
                    if ctrl.selected {
                        theme.accent.focus
                    } else if is_bypassed {
                        theme.text.muted
                    } else {
                        theme.text.primary
                    },
                    TextAlign::Left,
                );

                // Optional inline semantic pills (`BYP`, `×N`, `⚠ CTRL`, `M1`, `Ctrl:…`, Mod name)
                // and MIDI badge (`CC 74` / `LEARN…`).
                let badge_font = theme.font.small - 1.5;
                let badge_cw = theme.char_width(badge_font);
                let badge_text = if ctrl.midi_learning {
                    Some("LEARN…")
                } else {
                    ctrl.midi_badge.as_deref()
                };
                let badge_w = if let Some(bt) = badge_text {
                    (bt.chars().count() as f32 * badge_cw + 10.0).min(78.0)
                } else {
                    0.0
                };
                let badge_gap = if badge_w > 0.0 { 6.0 } else { 0.0 };

                let mut rendered_pills: Vec<(String, f32, Color, f32)> = Vec::new();
                if !ctrl.driver_pills.is_empty() && r.w >= 260.0 {
                    let max_pills = if r.w >= 420.0 { 3 } else { 2 };
                    let pill_budget = (r.w * 0.34).clamp(72.0, 196.0);
                    let mut used_w = 0.0_f32;
                    let total = ctrl.driver_pills.len();
                    for (idx, raw) in ctrl.driver_pills.iter().enumerate() {
                        if idx >= max_pills {
                            let rem = total - idx;
                            let more = format!("+{rem}");
                            let mw = (more.len() as f32 * badge_cw + 8.0).min(34.0);
                            if used_w + mw <= pill_budget {
                                rendered_pills.push((more, mw, theme.text.secondary, 0.0));
                            }
                            break;
                        }
                        let pill_kind =
                            ctrl.driver_pill_kinds.get(idx).copied().unwrap_or_default();
                        let (col, glow) = control_pill_style(pill_kind, theme);
                        let trimmed = trim_label(raw, 14);
                        let pw = (trimmed.chars().count() as f32 * badge_cw + 10.0).min(92.0);
                        let gap = if rendered_pills.is_empty() { 0.0 } else { 4.0 };
                        if used_w + gap + pw > pill_budget && !rendered_pills.is_empty() {
                            let rem = total - idx;
                            let more = format!("+{rem}");
                            let mw = (more.len() as f32 * badge_cw + 8.0).min(34.0);
                            if used_w + 4.0 + mw <= pill_budget {
                                rendered_pills.push((more, mw, theme.text.secondary, 0.0));
                            }
                            break;
                        }
                        rendered_pills.push((trimmed, pw, col, glow));
                        used_w += gap + pw;
                    }
                }
                let driver_pills_w: f32 = rendered_pills.iter().map(|p| p.1).sum::<f32>()
                    + rendered_pills.len().saturating_sub(1) as f32 * 4.0;
                let driver_gap = if driver_pills_w > 0.0 { 5.0 } else { 0.0 };
                // Optional Quick Panel pinned glyph badge (`✶`) on module/zone/rack controls.
                let pin_w = if is_pinned { 18.0 } else { 0.0 };
                let pin_gap = if is_pinned { 5.0 } else { 0.0 };
                let pills_total_w =
                    badge_w + badge_gap + driver_pills_w + driver_gap + pin_w + pin_gap;

                // Text-only rows reclaim the unused bar region so long labels stay on one line;
                // numeric rows flex up cleanly for live modulation spans while reserving bar width.
                let needed_val_w = ctrl.display.chars().count() as f32 * val_cw + 8.0;
                let max_text_val_w =
                    (r.right() - (label_x + label_w + 12.0) - pills_total_w - 6.0).max(76.0);
                let val_w = if ctrl.normalized.is_none() {
                    needed_val_w.clamp(76.0, max_text_val_w)
                } else {
                    let bar_val_cap = (r.w * 0.32).clamp(112.0, 164.0).min(max_text_val_w);
                    needed_val_w.clamp(76.0, bar_val_cap.max(76.0))
                };

                // Smooth GPU normalized parameter fill bar (`NormGaugeSpec`: recessed track at 0%,
                // bipolar center tick + center-outward fill, default detent, live modulation span).
                let bar_x = label_x + label_w + 8.0;
                let bar_w = (r.right() - val_w - pills_total_w - bar_x - 10.0).max(0.0);
                if bar_w >= 24.0 {
                    let track = Rect::new(bar_x, r.y + r.h * 0.5 - 3.5, bar_w, 7.0);
                    if ctrl.disabled {
                        dl.panel(
                            track,
                            theme.surface.recessed,
                            theme.border.hairline,
                            3.0,
                            1.0,
                            0.0,
                        );
                    } else if let Some(norm) = ctrl.normalized {
                        let bar_col = if ctrl.midi_learning {
                            theme.accent.warning_key
                        } else if is_bypassed {
                            theme.badges.bypass
                        } else if ctrl.controlled {
                            theme.accent.modulation
                        } else if ctrl.selected {
                            theme.accent.focus
                        } else {
                            theme.accent.routing
                        };
                        crate::widgets::primitives::draw_norm_gauge(
                            dl,
                            track,
                            crate::widgets::primitives::NormGaugeSpec {
                                base_norm: ctrl.base_normalized.unwrap_or(norm),
                                effective_norm: norm,
                                default_norm: ctrl.default_normalized,
                                bipolar: ctrl.bipolar,
                                accent: bar_col,
                                emissive: if ctrl.selected || ctrl.midi_learning {
                                    0.30
                                } else if is_bypassed {
                                    0.0
                                } else {
                                    0.10
                                },
                            },
                            theme,
                        );
                    }
                }

                let mut pill_right = r.right() - val_w - 10.0;
                if is_pinned {
                    let pr = Rect::new(pill_right - pin_w, r.y + 3.0, pin_w, (r.h - 6.0).max(12.0));
                    let (pbg, pbdr, pfg) = theme.pill_colors(theme.accent.warning_key, false);
                    dl.panel(pr, pbg, pbdr, theme.radii.badge, 1.0, 0.08);
                    dl.text(
                        pr,
                        "✶",
                        theme.font.small - 1.5,
                        true,
                        pfg,
                        TextAlign::Center,
                    );
                    pill_right -= pin_w + pin_gap;
                }
                if let Some(bt) = badge_text {
                    let br = Rect::new(
                        pill_right - badge_w,
                        r.y + 3.0,
                        badge_w,
                        (r.h - 6.0).max(12.0),
                    );
                    let col = if ctrl.midi_learning {
                        theme.accent.warning_key
                    } else {
                        theme.accent.routing
                    };
                    let (bbg, bbdr, bfg) = theme.pill_colors(col, ctrl.midi_learning);
                    dl.panel(
                        br,
                        bbg,
                        bbdr,
                        theme.radii.badge,
                        1.0,
                        if ctrl.midi_learning { 0.35 } else { 0.0 },
                    );
                    dl.text(
                        br,
                        bt,
                        badge_font,
                        ctrl.midi_learning,
                        bfg,
                        TextAlign::Center,
                    );
                    pill_right -= badge_w + badge_gap;
                }
                // Draw semantic pills right-to-left in reverse order so they read naturally left-to-right.
                for (text, pw, col, glow) in rendered_pills.iter().rev() {
                    let dr = Rect::new(pill_right - *pw, r.y + 3.0, *pw, (r.h - 6.0).max(12.0));
                    let (pbg, pbdr, pfg) = theme.pill_colors(*col, false);
                    dl.panel(dr, pbg, pbdr, theme.radii.badge, 1.0, *glow);
                    dl.text(dr, text.as_str(), badge_font, true, pfg, TextAlign::Center);
                    pill_right -= *pw + 4.0;
                }

                let max_val_c = (val_w / val_cw).floor().max(4.0) as usize;
                dl.text(
                    Rect::new(r.right() - val_w - 6.0, r.y, val_w, r.h),
                    trim_label(&ctrl.display, max_val_c),
                    theme.font.small,
                    ctrl.selected,
                    if ctrl.selected {
                        theme.accent.warning_key
                    } else if is_bypassed {
                        theme.text.muted
                    } else {
                        theme.text.secondary
                    },
                    TextAlign::Right,
                );
            }
        }
    }

    if let Some(sb) = scrollbar_area {
        let track = Rect::new(
            sb.right() - CONTROL_SCROLLBAR_WIDTH - 0.5,
            sb.y + 2.0,
            CONTROL_SCROLLBAR_WIDTH,
            (sb.h - 4.0).max(8.0),
        );
        crate::widgets::primitives::draw_vertical_scrollbar(
            dl,
            track,
            first,
            page_step,
            entries.len(),
            theme.dimmed(theme.focus_ring(theme.accent.focus), 0.58),
            theme,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draw_control_list_two_col_never_starts_col2_with_orphaned_unheaded_row() {
        let theme = Theme::cadence_dark();
        let mut controls = Vec::new();
        for i in 0..9 {
            controls.push(ControlView {
                label: format!("Param A{i}"),
                display: format!("{i}%"),
                normalized: Some(i as f32 / 8.0),
                base_normalized: Some(i as f32 / 8.0),
                default_normalized: None,
                bipolar: false,
                discrete: false,
                disabled: false,
                address: None,
                module: "OSC A",
                selected: i == 0,
                controlled: false,
                driver_pills: Vec::new(),
                driver_pill_kinds: Vec::new(),
                driver_bypassed: false,
                pinned: false,
                midi_badge: None,
                midi_learning: false,
            });
        }
        for i in 0..4 {
            controls.push(ControlView {
                label: format!("Param B{i}"),
                display: format!("{i}%"),
                normalized: Some(i as f32 / 3.0),
                base_normalized: Some(i as f32 / 3.0),
                default_normalized: None,
                bipolar: false,
                discrete: false,
                disabled: false,
                address: None,
                module: "FILTER",
                selected: false,
                controlled: false,
                driver_pills: Vec::new(),
                driver_pill_kinds: Vec::new(),
                driver_bypassed: false,
                pinned: false,
                midi_badge: None,
                midi_learning: false,
            });
        }

        let mut dl = DisplayList::new(960.0, 180.0, 1.0);
        draw_control_list(
            &mut dl,
            Rect::new(0.0, 0.0, 960.0, 180.0),
            &controls,
            0,
            &theme,
        );
        let texts: Vec<&str> = dl.base.texts.iter().map(|t| t.text.as_str()).collect();
        assert!(
            texts.iter().any(|t| t.contains("OSC A (CONT.)")),
            "expected `OSC A (CONT.)` continuation header when a large group spans the 2-col midpoint, got: {texts:?}"
        );

        let mut small_ctrls = Vec::new();
        for i in 0..4 {
            small_ctrls.push(ControlView {
                label: format!("O{i}"),
                display: "0".into(),
                normalized: Some(0.5),
                base_normalized: Some(0.5),
                default_normalized: None,
                bipolar: false,
                discrete: false,
                disabled: false,
                address: None,
                module: "OSC A",
                selected: i == 0,
                controlled: false,
                driver_pills: Vec::new(),
                driver_pill_kinds: Vec::new(),
                driver_bypassed: false,
                pinned: false,
                midi_badge: None,
                midi_learning: false,
            });
        }
        for i in 0..3 {
            small_ctrls.push(ControlView {
                label: format!("E{i}"),
                display: "0".into(),
                normalized: Some(0.5),
                base_normalized: Some(0.5),
                default_normalized: None,
                bipolar: false,
                discrete: false,
                disabled: false,
                address: None,
                module: "ENV",
                selected: false,
                controlled: false,
                driver_pills: Vec::new(),
                driver_pill_kinds: Vec::new(),
                driver_bypassed: false,
                pinned: false,
                midi_badge: None,
                midi_learning: false,
            });
        }
        for i in 0..2 {
            small_ctrls.push(ControlView {
                label: format!("L{i}"),
                display: "0".into(),
                normalized: Some(0.5),
                base_normalized: Some(0.5),
                default_normalized: None,
                bipolar: false,
                discrete: false,
                disabled: false,
                address: None,
                module: "LFO",
                selected: false,
                controlled: false,
                driver_pills: Vec::new(),
                driver_pill_kinds: Vec::new(),
                driver_bypassed: false,
                pinned: false,
                midi_badge: None,
                midi_learning: false,
            });
        }
        let mut dl2 = DisplayList::new(960.0, 190.0, 1.0);
        draw_control_list(
            &mut dl2,
            Rect::new(0.0, 0.0, 960.0, 190.0),
            &small_ctrls,
            0,
            &theme,
        );
        let col2_top = dl2
            .base
            .texts
            .iter()
            .filter(|t| t.rect.x > 400.0)
            .min_by(|a, b| a.rect.y.partial_cmp(&b.rect.y).unwrap())
            .expect("column 2 texts");
        assert_eq!(
            col2_top.text, "ENV",
            "small split group `ENV` must be pulled intact to row 0 of column 2"
        );
    }

    #[test]
    fn draw_object_renders_play_and_silence_previews_with_balanced_clips() {
        use cadence_app::layout::DeckKind;
        use cadence_app::view::ObjectPreviewNote;

        let theme = Theme::cadence_dark();
        let controls: Vec<ControlView> = (0..8)
            .map(|i| ControlView {
                module: if i < 4 { "LANE" } else { "CHAIN" },
                label: format!("Row {i}"),
                display: format!("val {i}"),
                normalized: Some(0.5),
                base_normalized: Some(0.5),
                default_normalized: None,
                bipolar: false,
                discrete: false,
                disabled: false,
                address: None,
                controlled: false,
                driver_pills: if i == 4 {
                    vec!["BYP".into(), "×3".into()]
                } else if i == 5 {
                    vec!["⚠ CTRL".into()]
                } else {
                    Vec::new()
                },
                driver_pill_kinds: if i == 4 {
                    vec![
                        ControlDriverPillKind::Bypassed,
                        ControlDriverPillKind::PointerCount,
                    ]
                } else if i == 5 {
                    vec![ControlDriverPillKind::Warning]
                } else {
                    Vec::new()
                },
                driver_bypassed: i == 4,
                pinned: false,
                selected: i == 0,
                midi_badge: None,
                midi_learning: false,
            })
            .collect();

        let play_view = ObjectDeckView {
            kind: DeckKind::Lane,
            title: "LANE Bass".into(),
            controls: controls.clone(),
            control_cursor: 0,
            warnings: vec!["Lane Bass: unresolved control 'bad_param'".into()],
            preview: Some(ObjectPreviewView {
                header: "LIVE PREVIEW · 32 steps · 2 notes".into(),
                total_steps: 32,
                steps_per_bar: 16,
                steps_per_beat: 4,
                min_midi: 36,
                max_midi: 60,
                min_note: "C2",
                mid_note: "C3",
                max_note: "C4",
                notes: vec![
                    ObjectPreviewNote {
                        step: 0.0,
                        gate: 2.0,
                        midi: 40,
                        velocity: 0.85,
                        local_exception: false,
                    },
                    ObjectPreviewNote {
                        step: 8.0,
                        gate: 1.5,
                        midi: 52,
                        velocity: 0.95,
                        local_exception: true,
                    },
                ],
                playhead_step: Some(8.5),
                is_silence: false,
                empty_hint: "No notes in span".into(),
            }),
        };

        let area = Rect::new(0.0, 0.0, 1100.0, 300.0);
        let sentinel = Rect::new(2.0, 2.0, 1096.0, 296.0);
        let mut dl = DisplayList::new(1100.0, 300.0, 1.0);
        dl.push_clip(sentinel);
        draw_object(&mut dl, area, &play_view, true, UiModeKind::Normal, &theme);
        assert_eq!(
            dl.current_clip(),
            sentinel,
            "draw_object must preserve clip stack balance for play preview"
        );
        let texts: Vec<&str> = dl.base.texts.iter().map(|t| t.text.as_str()).collect();
        assert!(
            texts
                .iter()
                .any(|t| t.contains("LIVE PREVIEW · 32 steps · 2 notes")),
            "expected preview header text, got: {texts:?}"
        );
        assert!(
            texts.contains(&"C4") && texts.contains(&"C2"),
            "expected min/max pitch margin labels, got: {texts:?}"
        );
        assert!(
            dl.base.emissive_count > 0,
            "expected emissive playhead / active note quad in preview"
        );
        // Controls stay strictly in a single left column even on wide 1100px viewports.
        assert!(
            dl.base
                .texts
                .iter()
                .filter(|t| t.text.starts_with("Row "))
                .all(|t| t.rect.x < 100.0),
            "left control list must remain single-column alongside preview card"
        );

        assert!(
            texts.iter().any(|t| t.contains("WARN")),
            "expected warning banner badge when ObjectDeckView.warnings is non-empty, got: {texts:?}"
        );
        assert!(
            texts.contains(&"BYP") && texts.contains(&"×3"),
            "expected distinct BYP and ×3 chain pills, got: {texts:?}"
        );
        assert!(
            texts.contains(&"⚠ CTRL"),
            "expected ⚠ CTRL chain warning pill, got: {texts:?}"
        );

        let silence_view = ObjectDeckView {
            kind: DeckKind::Placement,
            title: "SILENCE · Drums · B05 · every Chorus".into(),
            controls: controls.clone(),
            control_cursor: 0,
            warnings: Vec::new(),
            preview: Some(ObjectPreviewView {
                header: "SILENCE · 16 steps · blocks lower sheets".into(),
                total_steps: 16,
                steps_per_bar: 16,
                steps_per_beat: 4,
                min_midi: 48,
                max_midi: 72,
                min_note: "C3",
                mid_note: "C4",
                max_note: "C5",
                notes: Vec::new(),
                playhead_step: None,
                is_silence: true,
                empty_hint: "Blocks lower sheets on Drums".into(),
            }),
        };
        let mut dl_silence = DisplayList::new(1100.0, 300.0, 1.0);
        dl_silence.push_clip(sentinel);
        draw_object(
            &mut dl_silence,
            area,
            &silence_view,
            true,
            UiModeKind::Normal,
            &theme,
        );
        assert_eq!(
            dl_silence.current_clip(),
            sentinel,
            "draw_object must preserve clip stack balance for silence preview"
        );
        let silence_texts: Vec<&str> = dl_silence
            .base
            .texts
            .iter()
            .map(|t| t.text.as_str())
            .collect();
        assert!(
            silence_texts.contains(&"⊘ SILENCE"),
            "expected centered silence badge, got: {silence_texts:?}"
        );
        assert!(
            silence_texts
                .iter()
                .any(|t| t.contains("Blocks lower sheets on Drums")),
            "expected silence empty hint, got: {silence_texts:?}"
        );
        assert!(
            dl_silence.base.quads.len() > 20,
            "expected framed panel and dashed silence card quads"
        );

        // Narrow viewport (< 640px) skips preview cleanly with balanced clip stack.
        let narrow = Rect::new(0.0, 0.0, 500.0, 220.0);
        let narrow_sentinel = Rect::new(1.0, 1.0, 498.0, 218.0);
        let mut dl_narrow = DisplayList::new(500.0, 220.0, 1.0);
        dl_narrow.push_clip(narrow_sentinel);
        draw_object(
            &mut dl_narrow,
            narrow,
            &play_view,
            false,
            UiModeKind::Normal,
            &theme,
        );
        assert_eq!(dl_narrow.current_clip(), narrow_sentinel);
        assert!(
            !dl_narrow
                .base
                .texts
                .iter()
                .any(|t| t.text.contains("LIVE PREVIEW")),
            "narrow viewport must keep full width for controls without preview"
        );
    }

    #[test]
    fn control_list_renders_vertical_scrollbar_on_overflow_and_tracks_page_position() {
        let theme = Theme::cadence_dark();
        let make_controls = |count: usize, selected: usize| -> Vec<ControlView> {
            (0..count)
                .map(|i| ControlView {
                    module: "PARAMS",
                    label: format!("Control {i}"),
                    display: format!("{i}"),
                    normalized: Some(i as f32 / count.max(1) as f32),
                    base_normalized: Some(i as f32 / count.max(1) as f32),
                    default_normalized: None,
                    bipolar: false,
                    discrete: false,
                    disabled: false,
                    address: None,
                    controlled: false,
                    driver_pills: Vec::new(),
                    driver_pill_kinds: Vec::new(),
                    driver_bypassed: false,
                    pinned: false,
                    selected: i == selected,
                    midi_badge: None,
                    midi_learning: false,
                })
                .collect()
        };
        let area = Rect::new(0.0, 0.0, 420.0, 140.0);

        // 1. Short list fits cleanly without emitting a scrollbar track (`w == 3.5`).
        let mut dl_fit = DisplayList::new(area.w, area.h, 1.0);
        draw_control_list(&mut dl_fit, area, &make_controls(4, 0), 0, &theme);
        assert!(
            !dl_fit
                .base
                .quads
                .iter()
                .any(|q| (q.rect[2] - CONTROL_SCROLLBAR_WIDTH).abs() < 0.01),
            "non-overflowing control list must not emit a scrollbar"
        );

        // 2. Overflowing list emits scrollbar track + thumb at top when cursor == 0,
        //    and shifts thumb downward when cursor advances to the final page.
        let mut dl_top = DisplayList::new(area.w, area.h, 1.0);
        draw_control_list(&mut dl_top, area, &make_controls(24, 0), 0, &theme);
        let top_bars: Vec<_> = dl_top
            .base
            .quads
            .iter()
            .filter(|q| (q.rect[2] - CONTROL_SCROLLBAR_WIDTH).abs() < 0.01)
            .collect();
        assert_eq!(top_bars.len(), 2, "expected scrollbar track + thumb quads");
        let top_thumb_y = top_bars[1].rect[1];

        let mut dl_bot = DisplayList::new(area.w, area.h, 1.0);
        draw_control_list(&mut dl_bot, area, &make_controls(24, 23), 23, &theme);
        let bot_bars: Vec<_> = dl_bot
            .base
            .quads
            .iter()
            .filter(|q| (q.rect[2] - CONTROL_SCROLLBAR_WIDTH).abs() < 0.01)
            .collect();
        assert_eq!(bot_bars.len(), 2, "expected scrollbar track + thumb quads");
        let bot_thumb_y = bot_bars[1].rect[1];

        assert!(
            bot_thumb_y > top_thumb_y + 20.0,
            "scrollbar thumb must move down on later pages (top={top_thumb_y:.1} vs bot={bot_thumb_y:.1})"
        );
    }
}
