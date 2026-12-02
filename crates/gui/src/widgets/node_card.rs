//! Compass Cluster Hero Hub (`260×92`) & Compact Satellite (`204×52`) cards
//! (`ClusterCardView`) and on-demand Ghost slots (`GhostSlotView`).

use crate::display::{DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use crate::widgets::primitives::{
    draw_card_frame, draw_mono_text, draw_norm_gauge, draw_pill, measure_pill_width,
    mono_text_width, CardFrameSpec, NormGaugeSpec, PillStyle,
};
use cadence_app::view::{ClusterCardView, GhostSlotView};

/// Horizontal left-indent reserved inside a card's title row when an inline `BaseFloat`
/// Flash `SafeTag` badge is stamped on that card.
pub const FLASH_TAG_RESERVE_W: f32 = 24.0;

/// Render a Hero Hub (`260×92`) or Compact Satellite (`204×52`) `ClusterCardView` at `rect`.
pub fn draw_cluster_card(
    dl: &mut DisplayList,
    rect: Rect,
    card: &ClusterCardView,
    dimmed: bool,
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }
    dl.with_clip(rect, |dl| {
        let dom_col = theme.domain_color(card.domain);
        let alpha_mul = if dimmed {
            0.76
        } else if card.muted {
            0.72
        } else {
            1.0
        };
        let rail_col = if card.muted {
            theme.dimmed(theme.badges.bypass, 0.65 * alpha_mul)
        } else {
            theme.dimmed(dom_col, alpha_mul)
        };

        let (fill_top, fill_bot, border_col) =
            theme.card_surface(dom_col, card.is_hub, card.is_focused);
        let (border_w, emissive) = if card.is_focused {
            (
                2.0,
                theme.glow.focus_border * if card.is_hub { 1.65 } else { 1.35 },
            )
        } else if card.is_hub {
            (1.6, theme.glow.focus_border * 0.50)
        } else {
            (1.0, 0.0)
        };

        draw_card_frame(
            dl,
            rect,
            CardFrameSpec {
                fill_top: theme.dimmed(fill_top, alpha_mul),
                fill_bottom: theme.dimmed(fill_bot, alpha_mul),
                border: theme.dimmed(border_col, alpha_mul),
                border_width: border_w,
                radius: theme.radii.panel,
                emissive: if dimmed { emissive * 0.4 } else { emissive },
                left_rail: Some(rail_col),
                top_rail: card
                    .is_hub
                    .then_some(theme.dimmed(dom_col, 0.72 * alpha_mul)),
            },
            theme,
        );

        if card.is_hub && rect.h >= 72.0 {
            draw_hero_hub_contents(dl, rect, card, dom_col, theme);
        } else {
            draw_compact_satellite_contents(dl, rect, card, dom_col, theme);
        }
    });
}

fn draw_hero_hub_contents(
    dl: &mut DisplayList,
    rect: Rect,
    card: &ClusterCardView,
    dom_col: crate::theme::Color,
    theme: &Theme,
) {
    let pad_l = 11.0;
    let pad_r = 9.0;
    let row1_y = rect.y + 7.0;
    let row1_h = 19.0;
    let badge_h = 16.0;
    let badge_y = row1_y + (row1_h - badge_h) * 0.5;
    let mut rx = rect.right() - pad_r;

    let mut push_badge = |txt: &str, mut st: PillStyle| {
        st.font_size = (theme.font.small - 1.5).max(9.5);
        st.pad_x = 4.5;
        let w = measure_pill_width(txt, st, theme);
        if rx - w > rect.x + 96.0 {
            rx -= w;
            draw_pill(dl, Rect::new(rx, badge_y, w, badge_h), txt, st, theme);
            rx -= 4.0;
        }
    };

    if card.solo {
        push_badge(
            "S",
            PillStyle::solid_accent(theme.accent.warning_key, 0.25, theme),
        );
    }
    if card.muted {
        push_badge("M", PillStyle::badge(theme.badges.bypass, theme));
    }
    if card.is_cord_source {
        push_badge("⚡", PillStyle::badge(theme.accent.edit, theme));
    }
    if card.is_yank_source {
        push_badge("◈", PillStyle::badge(theme.accent.modulation, theme));
    }
    if card.is_active_context {
        push_badge("CTX", PillStyle::badge(theme.badges.conductor, theme));
    }
    if let Some(grp) = &card.group_badge {
        let short_grp = if grp.chars().count() > 10 {
            "⊞ GRP"
        } else {
            grp.as_str()
        };
        push_badge(
            short_grp,
            PillStyle::badge(theme.badges.inline_chain, theme),
        );
    }

    let mut lx = rect.x + pad_l;
    if card.flash_tag.is_some() {
        lx += FLASH_TAG_RESERVE_W;
    }
    let title_w = (rx - lx - 2.0).max(0.0);
    let title_col = if card.muted {
        theme.text.muted
    } else {
        theme.text.primary
    };
    draw_mono_text(
        dl,
        Rect::new(lx, row1_y, title_w, row1_h),
        &card.title,
        theme.font.body,
        true,
        title_col,
        TextAlign::Left,
        theme,
    );

    // 2. Inline algebraic chain or rich domain summary line.
    let sub_y = row1_y + row1_h + 1.0;
    let sub_h = 14.0;
    draw_mono_text(
        dl,
        Rect::new(rect.x + pad_l, sub_y, rect.w - pad_l - pad_r, sub_h),
        &card.summary_line,
        10.5,
        false,
        theme.muted_accent(dom_col),
        TextAlign::Left,
        theme,
    );

    // 3. Curated parameter bars (2–3 columns) with clean zero-state tracks.
    let underline_h = 3.0;
    let bottom_limit = rect.bottom() - underline_h - 4.0;
    let param_y = sub_y + sub_h + 4.0;
    let avail_h = bottom_limit - param_y;

    if !card.params.is_empty() && avail_h >= 24.0 {
        let count = card.params.len().min(3);
        let total_w = (rect.w - pad_l - pad_r).max(12.0);
        let gap = 8.0;
        let col_w = ((total_w - gap * (count.saturating_sub(1) as f32)) / count as f32).max(24.0);

        for (i, p) in card.params.iter().take(count).enumerate() {
            let cx = rect.x + pad_l + i as f32 * (col_w + gap);
            draw_mono_text(
                dl,
                Rect::new(cx, param_y, col_w, 11.0),
                &p.label,
                9.5,
                false,
                theme.text.muted,
                TextAlign::Left,
                theme,
            );
            draw_mono_text(
                dl,
                Rect::new(cx, param_y + 11.0, col_w, 12.0),
                &p.value_text,
                10.5,
                true,
                if p.modulated {
                    theme.accent.modulation
                } else {
                    theme.text.primary
                },
                TextAlign::Left,
                theme,
            );
            let bar_rect = Rect::new(cx, param_y + 26.5, col_w, 4.5);
            let is_unipolar_zero = !p.bipolar && p.base_norm <= 0.004 && p.effective_norm <= 0.004;
            if is_unipolar_zero {
                // Clean zero-state recessed track with zero stray thumb dot under zero-norm text.
                dl.panel(
                    bar_rect,
                    theme.meter.track_bg,
                    theme.border.subtle,
                    2.0,
                    1.0,
                    0.0,
                );
            } else {
                draw_norm_gauge(
                    dl,
                    bar_rect,
                    NormGaugeSpec {
                        base_norm: p.base_norm,
                        effective_norm: p.effective_norm,
                        default_norm: Some(p.default_norm),
                        bipolar: p.bipolar,
                        accent: dom_col,
                        emissive: 0.0,
                    },
                    theme,
                );
            }
        }
    }

    draw_activity_underline(dl, rect, pad_l, pad_r, underline_h, card, dom_col, theme);
}

fn draw_compact_satellite_contents(
    dl: &mut DisplayList,
    rect: Rect,
    card: &ClusterCardView,
    dom_col: crate::theme::Color,
    theme: &Theme,
) {
    let pad_l = 10.0;
    let pad_r = 8.0;
    let row1_y = rect.y + 5.0;
    let row1_h = 18.0;
    let badge_h = 15.0;
    let badge_y = row1_y + (row1_h - badge_h) * 0.5;
    let mut rx = rect.right() - pad_r;

    // Focused recenter affordance (`⏎`) on rightmost edge.
    if card.is_focused && !card.is_hub {
        let glyph = "⏎";
        let gw = mono_text_width(glyph, 11.0, theme).max(12.0);
        rx -= gw;
        draw_mono_text(
            dl,
            Rect::new(rx, row1_y, gw, row1_h),
            glyph,
            11.0,
            true,
            theme.focus_ring(theme.border.focused),
            TextAlign::Right,
            theme,
        );
        rx -= 3.0;
    }

    let mut push_badge = |txt: &str, mut st: PillStyle| {
        st.font_size = 9.5;
        st.pad_x = 4.0;
        let w = measure_pill_width(txt, st, theme);
        if rx - w > rect.x + 84.0 {
            rx -= w;
            draw_pill(dl, Rect::new(rx, badge_y, w, badge_h), txt, st, theme);
            rx -= 3.0;
        }
    };

    if card.is_cord_source {
        push_badge("⚡", PillStyle::badge(theme.accent.edit, theme));
    }
    if card.is_yank_source {
        push_badge("◈", PillStyle::badge(theme.accent.modulation, theme));
    }
    if card.solo {
        push_badge(
            "S",
            PillStyle::solid_accent(theme.accent.warning_key, 0.20, theme),
        );
    }
    if card.muted {
        push_badge("M", PillStyle::badge(theme.badges.bypass, theme));
    }
    if card.is_active_context {
        push_badge("CTX", PillStyle::badge(theme.badges.conductor, theme));
    }

    let mut lx = rect.x + pad_l;
    if card.flash_tag.is_some() {
        lx += FLASH_TAG_RESERVE_W;
    }
    let title_w = (rx - lx - 2.0).max(0.0);
    let title_col = if card.muted {
        theme.text.muted
    } else {
        theme.text.primary
    };
    draw_mono_text(
        dl,
        Rect::new(lx, row1_y, title_w, row1_h),
        &card.title,
        12.0,
        card.is_focused,
        title_col,
        TextAlign::Left,
        theme,
    );

    // Single crisp summary line below title.
    let underline_h = 2.5;
    let sub_y = row1_y + row1_h + 2.0;
    let sub_h = (rect.bottom() - underline_h - 4.0 - sub_y).max(12.0);
    draw_mono_text(
        dl,
        Rect::new(
            rect.x + pad_l,
            sub_y,
            (rect.w - pad_l - pad_r).max(0.0),
            sub_h,
        ),
        &card.summary_line,
        10.5,
        false,
        if card.is_focused {
            theme.muted_accent(dom_col)
        } else {
            theme.text.secondary
        },
        TextAlign::Left,
        theme,
    );

    draw_activity_underline(dl, rect, pad_l, pad_r, underline_h, card, dom_col, theme);
}

#[allow(clippy::too_many_arguments)]
fn draw_activity_underline(
    dl: &mut DisplayList,
    rect: Rect,
    pad_l: f32,
    pad_r: f32,
    underline_h: f32,
    card: &ClusterCardView,
    dom_col: crate::theme::Color,
    theme: &Theme,
) {
    let ul_rect = Rect::new(
        rect.x + pad_l,
        rect.bottom() - underline_h - 2.0,
        (rect.w - pad_l - pad_r).max(0.0),
        underline_h,
    );
    dl.rounded(ul_rect, theme.surface.recessed, 1.25);
    let act = card.activity.clamp(0.0, 1.0);
    if act > 0.01 && !card.muted {
        dl.rounded_glow(
            Rect::new(ul_rect.x, ul_rect.y, (ul_rect.w * act).max(3.0), ul_rect.h),
            dom_col,
            1.25,
            theme.glow.scope * 0.55 * act,
        );
    }
}

/// Render an on-demand ghost sector attachment slot (`a` armed: `+ Input (ah)`, `+ Out (al)`, etc.).
pub fn draw_ghost_slot(dl: &mut DisplayList, rect: Rect, ghost: &GhostSlotView, theme: &Theme) {
    if rect.is_empty() || !ghost.armed {
        return;
    }
    let (fill, border, text_color) = theme.pill_colors(theme.accent.edit, true);
    let style = PillStyle {
        fill,
        border,
        text_color,
        font_size: theme.font.small,
        bold: true,
        radius: theme.radii.pill,
        border_width: 1.5,
        emissive: theme.glow.edit_border * 0.55,
        pad_x: 8.0,
    };
    let needed_w = measure_pill_width(&ghost.label, style, theme);
    let final_rect = if needed_w > rect.w {
        let [cx, _] = rect.center();
        Rect::new((cx - needed_w * 0.5).max(4.0), rect.y, needed_w, rect.h)
    } else {
        rect
    };
    draw_pill(dl, final_rect, &ghost.label, style, theme);
}
