//! Spacious Compass Cluster Hub & Sector cards (`ClusterCardView`) and Ghost slots (`GhostSlotView`).

use crate::display::{DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use crate::widgets::primitives::{
    draw_card_frame, draw_mono_text, draw_norm_gauge, draw_pill, draw_safe_tag, measure_pill_width,
    CardFrameSpec, NormGaugeSpec, PillStyle,
};
use cadence_app::view::prelude::SignalKind;
use cadence_app::view::{ClusterCardView, GhostSlotView};

fn domain_badge_text(domain: SignalKind) -> &'static str {
    match domain {
        SignalKind::Score => "SCORE",
        SignalKind::Events => "EVENTS",
        SignalKind::Control => "CTRL",
        SignalKind::Audio => "AUDIO",
    }
}

/// Render a spacious Hub or sector `ClusterCardView` at screen-space `rect`.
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
        let alpha_mul = if dimmed { 0.78 } else { 1.0 };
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
            (1.5, theme.glow.focus_border * 0.45)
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
                    .then_some(theme.dimmed(dom_col, 0.65 * alpha_mul)),
            },
            theme,
        );

        let pad_l = 10.0;
        let pad_r = 8.0;
        let top_pad = if card.is_hub { 6.0 } else { 5.0 };

        // 1. Header row: optional `f` Flash SafeTag + Title on left; S / M / CTX / Group badges on right.
        let row1_h = (rect.h * 0.26).clamp(16.0, 21.0);
        let row1_y = rect.y + top_pad;
        let mut rx = rect.right() - pad_r;
        let badge_h = (row1_h - 2.0).clamp(14.0, 18.0);
        let badge_y = row1_y + (row1_h - badge_h) * 0.5;

        let mut push_badge = |txt: &str, mut st: PillStyle| {
            st.font_size = (theme.font.small - 1.0).max(9.5);
            st.pad_x = 4.5;
            let w = measure_pill_width(txt, st, theme);
            if rx - w > rect.x + 84.0 {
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
        if card.is_active_context {
            push_badge("CTX", PillStyle::badge(theme.badges.conductor, theme));
        }
        if let Some(grp) = &card.group_badge {
            let short_grp = if rect.w < 210.0 && grp.chars().count() > 6 {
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
        if let Some(ftag) = card.flash_tag {
            let tag_s = ftag.as_char().to_string();
            let used = draw_safe_tag(
                dl,
                lx,
                badge_y,
                badge_h,
                &tag_s,
                true,
                theme.accent.edit,
                theme,
            );
            lx += used + 5.0;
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

        // 2. Subtitle row (when vertical height allows spacious 3-row layout >= 70 px).
        let underline_h = 3.0;
        let bottom_limit = rect.bottom() - underline_h - 4.0;
        let mut content_y = row1_y + row1_h + 2.0;

        if rect.h >= 70.0 {
            let sub_h = 15.0;
            let sub_txt = format!("{} · {}", domain_badge_text(card.domain), card.kind_label);
            draw_mono_text(
                dl,
                Rect::new(rect.x + pad_l, content_y, rect.w - pad_l - pad_r, sub_h),
                &sub_txt,
                (theme.font.small - 0.5).max(10.0),
                false,
                theme.muted_accent(dom_col),
                TextAlign::Left,
                theme,
            );
            content_y += sub_h + 3.0;
        }

        // 3. Compact read-only parameter summary row (up to 3 horizontal columns).
        let avail_param_h = bottom_limit - content_y;
        if !card.params.is_empty() && avail_param_h >= 15.0 {
            let count = card.params.len().min(3);
            let total_w = (rect.w - pad_l - pad_r).max(12.0);
            let gap = 8.0;
            let col_w =
                ((total_w - gap * (count.saturating_sub(1) as f32)) / count as f32).max(20.0);

            for (i, p) in card.params.iter().take(count).enumerate() {
                let cx = rect.x + pad_l + i as f32 * (col_w + gap);
                if avail_param_h >= 27.0 {
                    // Spacious 3-tier column: muted label on top, bold formatted value below, gauge bar under.
                    draw_mono_text(
                        dl,
                        Rect::new(cx, content_y, col_w, 11.0),
                        &p.label,
                        9.5,
                        false,
                        theme.text.muted,
                        TextAlign::Left,
                        theme,
                    );
                    draw_mono_text(
                        dl,
                        Rect::new(cx, content_y + 11.0, col_w, 12.0),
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
                    draw_norm_gauge(
                        dl,
                        Rect::new(cx, content_y + 24.0, col_w, 4.5),
                        NormGaugeSpec {
                            base_norm: p.base_norm,
                            effective_norm: p.effective_norm,
                            default_norm: None,
                            bipolar: false,
                            accent: dom_col,
                            emissive: 0.0,
                        },
                        theme,
                    );
                } else if avail_param_h >= 20.0 {
                    draw_mono_text(
                        dl,
                        Rect::new(cx, content_y, col_w, 12.0),
                        &p.value_text,
                        10.0,
                        true,
                        theme.text.secondary,
                        TextAlign::Left,
                        theme,
                    );
                    draw_norm_gauge(
                        dl,
                        Rect::new(cx, content_y + 13.0, col_w, 4.5),
                        NormGaugeSpec {
                            base_norm: p.base_norm,
                            effective_norm: p.effective_norm,
                            default_norm: None,
                            bipolar: false,
                            accent: dom_col,
                            emissive: 0.0,
                        },
                        theme,
                    );
                } else {
                    draw_mono_text(
                        dl,
                        Rect::new(cx, content_y, col_w, avail_param_h),
                        &p.value_text,
                        10.0,
                        false,
                        theme.text.secondary,
                        TextAlign::Left,
                        theme,
                    );
                }
            }
        } else if card.params.is_empty() && avail_param_h >= 14.0 && rect.h < 70.0 {
            draw_mono_text(
                dl,
                Rect::new(
                    rect.x + pad_l,
                    content_y,
                    rect.w - pad_l - pad_r,
                    avail_param_h,
                ),
                &card.kind_label,
                10.5,
                false,
                theme.text.muted,
                TextAlign::Left,
                theme,
            );
        }

        // 4. Live progress / audio activity underline along bottom inside edge.
        let ul_rect = Rect::new(
            rect.x + pad_l,
            rect.bottom() - underline_h - 2.0,
            (rect.w - pad_l - pad_r).max(0.0),
            underline_h,
        );
        dl.rounded(ul_rect, theme.surface.recessed, 1.5);
        let act = card.activity.clamp(0.0, 1.0);
        if act > 0.01 && !card.muted {
            dl.rounded_glow(
                Rect::new(ul_rect.x, ul_rect.y, (ul_rect.w * act).max(3.0), ul_rect.h),
                dom_col,
                1.5,
                theme.glow.scope * 0.55 * act,
            );
        }
    });
}

/// Render a ghost sector attachment slot (`a + h/j/k/l`).
pub fn draw_ghost_slot(dl: &mut DisplayList, rect: Rect, ghost: &GhostSlotView, theme: &Theme) {
    if rect.is_empty() {
        return;
    }
    let style = if ghost.armed {
        let (fill, border, text_color) = theme.pill_colors(theme.accent.edit, true);
        PillStyle {
            fill,
            border,
            text_color,
            font_size: theme.font.small,
            bold: true,
            radius: theme.radii.pill,
            border_width: 1.5,
            emissive: theme.glow.edit_border * 0.55,
            pad_x: 6.0,
        }
    } else {
        PillStyle {
            fill: theme.dimmed(theme.surface.recessed, 0.55),
            border: theme.border.subtle,
            text_color: theme.text.muted,
            font_size: (theme.font.small - 0.5).max(10.0),
            bold: false,
            radius: theme.radii.pill,
            border_width: 1.0,
            emissive: 0.0,
            pad_x: 6.0,
        }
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
