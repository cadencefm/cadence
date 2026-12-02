//! Persistent Multi-Macro Performance Dock (`MacroStripView`, `g -> m`):
//! renders all project `Macro` nodes with base/effective gauges, live modulation deltas,
//! formatted value readouts, bound target counts, and quick target summaries.

use crate::canvas::piano_roll::draw_drawer_shell;
use crate::display::{centered_window_start, DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use crate::widgets::primitives::{
    draw_card_frame, draw_mono_text, draw_norm_gauge, draw_pill, measure_pill_width, CardFrameSpec,
    NormGaugeSpec, PillStyle,
};
use cadence_app::view::{MacroStripItemView, MacroStripView};

/// Render `MacroStripView` and return the screen-space `[x, y]` of the selected macro card.
pub fn draw_macro_strip_drawer(
    dl: &mut DisplayList,
    rect: Rect,
    ms: &MacroStripView,
    has_focus: bool,
    theme: &Theme,
) -> [f32; 2] {
    if rect.is_empty() {
        return rect.center();
    }
    dl.with_clip(rect, |dl| {
        let sel_name = ms
            .macros
            .get(ms.selected_macro)
            .map_or("None", |m| m.name.as_str());
        let meta = format!("{} macros · Selected: {}", ms.macros.len(), sel_name);
        let inner = draw_drawer_shell(
            dl,
            rect,
            "MACRO STRIP",
            "Project Performance Macros",
            &meta,
            has_focus,
            theme,
        );
        if inner.is_empty() {
            return rect.center();
        }

        if ms.macros.is_empty() {
            draw_mono_text(
                dl,
                inner,
                "No project Macros yet — press [n] to create Macro 1",
                theme.font.body,
                false,
                theme.text.muted,
                TextAlign::Center,
                theme,
            );
            return inner.center();
        }

        let min_card_w = 176.0;
        let max_card_w = 248.0;
        let gap = 10.0;
        let max_vis = (((inner.w + gap) / (min_card_w + gap)).floor() as usize).max(1);
        let start = centered_window_start(ms.selected_macro, ms.macros.len(), max_vis);
        let vis_count = ms.macros.len().saturating_sub(start).min(max_vis).max(1);
        let card_w = (((inner.w - gap * (vis_count - 1) as f32) / vis_count as f32)
            .min(max_card_w))
        .max(132.0);

        let mut focal_anchor = inner.center();
        for (vi, item) in ms.macros.iter().skip(start).take(vis_count).enumerate() {
            let cx = inner.x + vi as f32 * (card_w + gap);
            let cr = Rect::new(cx, inner.y, card_w, inner.h);
            if item.selected {
                focal_anchor = cr.center();
            }
            draw_macro_card(dl, cr, start + vi, item, has_focus, theme);
        }

        focal_anchor
    })
}

fn draw_macro_card(
    dl: &mut DisplayList,
    rect: Rect,
    index: usize,
    item: &MacroStripItemView,
    has_focus: bool,
    theme: &Theme,
) {
    let accent = if item.modulated {
        theme.accent.modulation
    } else {
        theme.badges.target_macro
    };
    let (fill_top, fill_bottom, base_border) =
        theme.card_surface(accent, item.selected, item.selected && has_focus);
    draw_card_frame(
        dl,
        rect,
        CardFrameSpec {
            fill_top,
            fill_bottom,
            border: if item.selected {
                theme.focus_ring(if has_focus { theme.accent.edit } else { accent })
            } else {
                base_border
            },
            border_width: if item.selected { 1.7 } else { 1.0 },
            radius: theme.radii.panel,
            emissive: if item.selected && has_focus {
                theme.glow.edit_border * 0.5
            } else {
                0.0
            },
            left_rail: Some(accent),
            top_rail: None,
        },
        theme,
    );

    let inner = rect.inset(11.0, 8.0);
    if inner.is_empty() {
        return;
    }

    // 1. Header: M# index badge + macro name + MOD / ± badges.
    let hdr_h = 20.0;
    let idx_lbl = format!("M{}", index + 1);
    let mut idx_st = if item.selected {
        PillStyle::solid_accent(accent, 0.25, theme)
    } else {
        PillStyle::badge(accent, theme)
    };
    idx_st.font_size = 9.5;
    idx_st.pad_x = 5.0;
    let idx_w = measure_pill_width(&idx_lbl, idx_st, theme);
    draw_pill(
        dl,
        Rect::new(inner.x, inner.y + 1.0, idx_w, hdr_h - 2.0),
        &idx_lbl,
        idx_st,
        theme,
    );

    let mut rx = inner.right();
    if item.modulated {
        let mut mst = PillStyle::badge(theme.accent.modulation, theme);
        mst.font_size = 9.0;
        mst.pad_x = 4.0;
        let mw = measure_pill_width("MOD", mst, theme);
        rx -= mw;
        draw_pill(
            dl,
            Rect::new(rx, inner.y + 1.0, mw, hdr_h - 2.0),
            "MOD",
            mst,
            theme,
        );
        rx -= 4.0;
    }
    if item.bipolar {
        let mut bst = PillStyle::subtle(theme);
        bst.font_size = 9.0;
        bst.pad_x = 4.0;
        let bw = measure_pill_width("±", bst, theme);
        rx -= bw;
        draw_pill(
            dl,
            Rect::new(rx, inner.y + 1.0, bw, hdr_h - 2.0),
            "±",
            bst,
            theme,
        );
        rx -= 4.0;
    }

    draw_mono_text(
        dl,
        Rect::new(
            inner.x + idx_w + 6.0,
            inner.y,
            (rx - (inner.x + idx_w + 8.0)).max(20.0),
            hdr_h,
        ),
        &item.name,
        theme.font.small,
        true,
        theme.text.primary,
        TextAlign::Left,
        theme,
    );

    // 2. Large studio value readout + base/effective gauge bar.
    let val_y = inner.y + hdr_h + 6.0;
    draw_mono_text(
        dl,
        Rect::new(inner.x, val_y, inner.w * 0.56, 22.0),
        &item.value_label,
        15.0,
        true,
        if item.selected {
            theme.accent.edit
        } else {
            theme.text.primary
        },
        TextAlign::Left,
        theme,
    );

    let tgt_lbl = if item.target_count == 1 {
        "1 target".to_string()
    } else {
        format!("{} targets", item.target_count)
    };
    let mut tgt_st = if item.target_count > 0 {
        PillStyle::badge(theme.badges.target_node, theme)
    } else {
        PillStyle::subtle(theme)
    };
    tgt_st.font_size = 9.5;
    tgt_st.pad_x = 5.0;
    let tw = measure_pill_width(&tgt_lbl, tgt_st, theme);
    draw_pill(
        dl,
        Rect::new(inner.right() - tw, val_y + 2.0, tw, 18.0),
        &tgt_lbl,
        tgt_st,
        theme,
    );

    let gauge_y = val_y + 26.0;
    draw_norm_gauge(
        dl,
        Rect::new(inner.x, gauge_y, inner.w, 10.0),
        NormGaugeSpec {
            base_norm: item.base_norm,
            effective_norm: item.effective_norm,
            default_norm: Some(item.default_norm),
            bipolar: item.bipolar,
            accent: if item.selected {
                theme.accent.edit
            } else {
                accent
            },
            emissive: if item.selected {
                theme.glow.override_bar * 0.5
            } else {
                0.0
            },
        },
        theme,
    );

    // 3. Bound target summaries list.
    let list_y = gauge_y + 16.0;
    let avail_h = (inner.bottom() - list_y).max(0.0);
    if avail_h < 14.0 {
        return;
    }
    if item.target_summaries.is_empty() {
        draw_mono_text(
            dl,
            Rect::new(inner.x, list_y, inner.w, 16.0),
            "Unbound · use [W] on any param",
            10.0,
            false,
            theme.text.muted,
            TextAlign::Left,
            theme,
        );
    } else {
        let row_h = 15.0;
        for (i, summary) in item.target_summaries.iter().enumerate() {
            let ry = list_y + i as f32 * row_h;
            if ry + row_h > inner.bottom() + 2.0 {
                break;
            }
            dl.rounded(
                Rect::new(inner.x, ry + 5.0, 4.0, 4.0),
                theme.badges.target_node,
                2.0,
            );
            draw_mono_text(
                dl,
                Rect::new(inner.x + 8.0, ry, (inner.w - 8.0).max(16.0), row_h),
                summary,
                10.0,
                false,
                theme.text.secondary,
                TextAlign::Left,
                theme,
            );
        }
    }
}
