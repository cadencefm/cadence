//! GPU Take deck: horizontal bar-by-bar strip of an explicitly armed take,
//! showing heard song bars, loop passes, glowing live overrides, mid-take edits,
//! range selection, `X` discard, and `k`/`Enter` Keep.
use crate::chrome::{draw_deck_frame, DeckFrameSpec};
use crate::display::{centered_window_start, trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitTarget, TakeHit};
use crate::theme::Theme;
use crate::widgets::primitives::draw_glass_top_sheen;
use cadence_app::view::{TakeDeckView, UiModeKind};

#[cfg(test)]
pub fn draw_take(
    dl: &mut DisplayList,
    area: Rect,
    view: &TakeDeckView,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    draw_take_with_scroll(dl, area, view, None, focused, mode, theme);
}

pub fn draw_take_with_scroll(
    dl: &mut DisplayList,
    area: Rect,
    view: &TakeDeckView,
    bar_scroll: Option<usize>,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    let badge = if view.empty {
        if view.take_armed {
            "ARMED".into()
        } else {
            "UNARMED".into()
        }
    } else {
        let rec = if view.recovery_required && view.active_recording {
            "● REC · SAVE FAILED"
        } else if view.recovery_required {
            "SAVE FAILED"
        } else if view.take_capped {
            "● REC · CAPPED"
        } else if view.active_recording {
            "● REC"
        } else if view.take_armed {
            "SEALED · ARM"
        } else {
            "SEALED"
        };
        let range = match view.mark_range {
            Some((a, b)) if view.visual_selecting => {
                format!(" · VISUAL B{:02}–{:02}", a + 1, b + 1)
            }
            Some((a, b)) => format!(" · mark B{:02}–{:02}", a + 1, b + 1),
            None => format!(" · bar {:02}/{}", view.cursor_bar + 1, view.total_bars),
        };
        format!("{rec} · {} bars{range}", view.total_bars)
    };
    let accent = if view.active_recording || view.recovery_required {
        theme.accent.alert
    } else if view.visual_selecting || view.take_armed {
        theme.accent.warning_key
    } else {
        theme.accent.focus
    };
    let inner = draw_deck_frame(
        dl,
        area,
        &DeckFrameSpec {
            title: "TAKE",
            right_badge: Some(&badge),
            accent,
            focused,
            mode,
        },
        theme,
    );
    if inner.w < 120.0 || inner.h < 48.0 {
        return;
    }
    dl.with_lens_geometry(inner, theme, |dl, inner, theme| {
        if view.empty {
            let pad = theme.scale_px(12.0);
            let content = inner.inset(pad, pad);
            if content.is_empty() {
                return;
            }
            let btn_lbl = if view.take_armed {
                "■ Disarm Take"
            } else {
                "● Arm Take"
            };
            let btn_font = theme.font.small;
            let btn_w = (btn_lbl.chars().count() as f32 * theme.char_width(btn_font)
                + theme.scale_px(22.0))
            .clamp(theme.scale_px(96.0), theme.scale_px(164.0))
            .min(content.w);
            let btn_h = theme.scale_px(26.0).min(content.h);
            let btn_r = Rect::new(content.x, content.y, btn_w, btn_h);
            let btn_accent = if view.take_armed {
                theme.accent.alert
            } else {
                theme.accent.warning_key
            };
            let (bg, border, fg) = theme.pill_colors(btn_accent, view.take_armed);
            dl.panel(
                btn_r,
                bg,
                border,
                theme.radii.pill,
                if view.take_armed {
                    theme.stroke.focus
                } else {
                    theme.stroke.hairline
                },
                if view.take_armed {
                    theme.glow.active
                } else {
                    theme.glow.subtle
                },
            );
            dl.text(btn_r, btn_lbl, btn_font, true, fg, TextAlign::Center);
            dl.push_hit_rect(btn_r, HitTarget::Take(TakeHit::ArmToggle));

            let msg = if view.take_armed {
                "Recording starts with playback."
            } else {
                "Capture live variations and edits during playback."
            };
            let text_y = btn_r.bottom() + theme.scale_px(8.0);
            let text_h = (content.bottom() - text_y).min(theme.scale_px(20.0).max(16.0));
            if text_h >= 14.0 {
                let max_empty = (content.w / theme.char_width(theme.font.body))
                    .floor()
                    .max(12.0) as usize;
                dl.text(
                    Rect::new(content.x, text_y, content.w, text_h),
                    trim_label(msg, max_empty),
                    theme.font.body,
                    false,
                    theme.text.muted,
                    TextAlign::Left,
                );
            }
            return;
        }

        let (body, footer) = inner.split_bottom(22.0);
        let (bars_area, events_area) = if body.h >= 86.0 {
            body.split_bottom(24.0)
        } else {
            (body, Rect::new(body.x, body.bottom(), body.w, 0.0))
        };

        // Horizontal scrolling bar cards centered on cursor_bar with `+N` overflow badge when clipped.
        let card_w = (bars_area.w / 12.0).clamp(58.0, 108.0);
        let gap = 4.0;
        let raw_visible = ((bars_area.w + gap) / (card_w + gap)).floor().max(1.0) as usize;
        let bars_overflow = view.bars.len() > raw_visible && bars_area.w >= card_w + 40.0;
        let (cards_strip, bar_overflow_pill) = if bars_overflow {
            let (left, right) = bars_area.split_right(36.0);
            (
                Rect::new(left.x, left.y, (left.w - 4.0).max(card_w), left.h),
                Some(right),
            )
        } else {
            (bars_area, None)
        };
        let visible = ((cards_strip.w + gap) / (card_w + gap)).floor().max(1.0) as usize;
        let first = bar_scroll.map_or_else(
            || centered_window_start(view.cursor_bar, view.total_bars, visible),
            |off| off.min(view.total_bars.saturating_sub(visible)),
        );
        let shown_bars = view.bars.len().saturating_sub(first).min(visible);
        let hidden_bars = view.bars.len().saturating_sub(shown_bars);

        let hdr_font = theme.font.caption;
        let hdr_cw = theme.char_width(hdr_font);
        let body_font = theme.font.caption;
        let body_cw = theme.char_width(body_font);

        for (vis_idx, bar) in view.bars.iter().skip(first).take(visible).enumerate() {
            let x = cards_strip.x + vis_idx as f32 * (card_w + gap);
            let r = Rect::new(
                x,
                cards_strip.y + 2.0,
                card_w,
                (cards_strip.h - 6.0).max(24.0),
            );
            dl.push_hit_rect(
                r,
                HitTarget::Take(TakeHit::BarCard(bar.take_bar.saturating_sub(1))),
            );
            let (fill_top, fill_bot, border, border_w, glow, emphasized) = if bar.selected {
                let sel_accent = if view.visual_selecting {
                    theme.accent.warning_key
                } else {
                    theme.accent.focus
                };
                (
                    theme.tint_surface(sel_accent, 0.72),
                    theme.tint_surface(sel_accent, 0.30),
                    theme.focus_ring(sel_accent),
                    1.6,
                    0.14,
                    true,
                )
            } else if bar.in_mark {
                let mark_accent = if view.visual_selecting {
                    theme.accent.warning_key
                } else {
                    theme.accent.routing
                };
                (
                    theme.tint_surface(mark_accent, 0.48),
                    theme.tint_surface(mark_accent, 0.18),
                    theme.focus_ring(mark_accent),
                    1.0,
                    0.08,
                    true,
                )
            } else if !bar.overrides.is_empty() {
                (
                    theme.tint_surface(theme.accent.override_bar, 0.30),
                    theme.surface.recessed,
                    theme.border.hairline,
                    1.0,
                    0.0,
                    false,
                )
            } else {
                (
                    theme.surface.elevated,
                    theme.surface.recessed,
                    theme.border.subtle,
                    1.0,
                    0.0,
                    false,
                )
            };
            dl.quad_full(
                r,
                QuadStyle::gradient(fill_top, fill_bot)
                    .with_radius(theme.radii.pill)
                    .with_border(border, border_w)
                    .with_emissive(glow),
            );
            if emphasized {
                draw_glass_top_sheen(dl, r, 4.0, theme.glass.highlight);
            }

            let (hdr, rest) = r.inset(5.0, 3.0).split_top(16.0);
            let hdr_lbl = match (bar.song_bar, bar.in_loop) {
                (Some(sb), true) => format!("{:02} ↩B{:02}", bar.take_bar, sb),
                (Some(sb), false) => format!("{:02} B{:02}", bar.take_bar, sb),
                (None, _) => format!("{:02} ···", bar.take_bar),
            };
            let hdr_text_rect = if bar.edited {
                Rect::new(hdr.x, hdr.y, (hdr.w - 11.0).max(0.0), hdr.h)
            } else {
                hdr
            };
            let hdr_color = if bar.selected || bar.in_mark {
                theme.text.primary
            } else if bar.in_loop {
                theme.accent.routing
            } else {
                theme.text.secondary
            };
            let max_hdr_c = (hdr_text_rect.w / hdr_cw).floor().max(2.0) as usize;
            dl.text(
                hdr_text_rect,
                trim_label(&hdr_lbl, max_hdr_c),
                hdr_font,
                bar.selected || bar.in_mark,
                hdr_color,
                TextAlign::Left,
            );
            if bar.edited {
                dl.text(
                    hdr,
                    "✶",
                    theme.font.small,
                    true,
                    theme.accent.warning_key,
                    TextAlign::Right,
                );
            }

            // Active live overrides inside this bar with `+N` overflow badge when more exist than fit.
            let mut cy = rest.y + 2.0;
            let ov_avail_h = (r.bottom() - 2.0 - cy).max(0.0);
            let max_ov_slots = ((ov_avail_h + 2.0) / 16.0).floor() as usize;
            let total_ov = bar.overrides.len();
            if total_ov > 0 && max_ov_slots > 0 {
                let overflow_ov = total_ov > max_ov_slots;
                let direct_count = if overflow_ov && max_ov_slots >= 2 {
                    max_ov_slots - 1
                } else {
                    total_ov.min(max_ov_slots)
                };
                let hidden_ov = total_ov.saturating_sub(direct_count);
                let inline_badge_w = if overflow_ov && max_ov_slots == 1 {
                    24.0_f32.min(rest.w * 0.42)
                } else {
                    0.0
                };
                for (lane_idx, node_name) in bar.overrides.iter().take(direct_count) {
                    let chip_w =
                        (rest.w - inline_badge_w - if inline_badge_w > 0.0 { 2.0 } else { 0.0 })
                            .max(12.0);
                    let chip = Rect::new(rest.x, cy, chip_w, 14.0);
                    let col = theme.track_color(*lane_idx);
                    let (cbg, cborder, _) = theme.pill_colors(col, true);
                    dl.panel(
                        chip,
                        cbg,
                        cborder,
                        2.0,
                        theme.stroke.hairline,
                        theme.glow.none,
                    );
                    let max_c = ((chip.w - 6.0).max(0.0) / body_cw).floor().max(1.0) as usize;
                    dl.text(
                        chip.inset(3.0, 0.0),
                        trim_label(node_name, max_c),
                        body_font,
                        true,
                        theme.text.primary,
                        TextAlign::Left,
                    );
                    if inline_badge_w > 0.0 && hidden_ov > 0 {
                        let more_r = Rect::new(chip.right() + 2.0, cy, inline_badge_w, 14.0);
                        let (mbg, mborder, mfg) =
                            theme.pill_colors(theme.accent.override_bar, false);
                        dl.panel(
                            more_r,
                            mbg,
                            mborder,
                            2.0,
                            theme.stroke.hairline,
                            theme.glow.none,
                        );
                        dl.text(
                            more_r,
                            format!("+{hidden_ov}"),
                            body_font,
                            true,
                            mfg,
                            TextAlign::Center,
                        );
                    }
                    cy += 16.0;
                }
                if overflow_ov && max_ov_slots >= 2 && hidden_ov > 0 {
                    let more_chip = Rect::new(rest.x, cy, rest.w, 14.0);
                    let (mbg, mborder, mfg) = theme.pill_colors(theme.accent.override_bar, false);
                    dl.panel(
                        more_chip,
                        mbg,
                        mborder,
                        2.0,
                        theme.stroke.hairline,
                        theme.glow.none,
                    );
                    let max_m = ((more_chip.w - 6.0).max(0.0) / body_cw).floor().max(2.0) as usize;
                    let more_lbl = if max_m >= 7 {
                        format!("+{hidden_ov} more")
                    } else {
                        format!("+{hidden_ov}")
                    };
                    dl.text(
                        more_chip.inset(3.0, 0.0),
                        trim_label(&more_lbl, max_m),
                        body_font,
                        true,
                        mfg,
                        TextAlign::Center,
                    );
                }
            }
            if bar.overrides.is_empty() && rest.h >= 14.0 {
                let body_color = if bar.selected {
                    if bar.muted_lanes > 0 {
                        theme.text.primary
                    } else {
                        theme.text.secondary
                    }
                } else if bar.in_mark || bar.muted_lanes > 0 {
                    theme.text.secondary
                } else {
                    theme.text.muted
                };
                let body_txt = if bar.muted_lanes > 0 {
                    format!("{} muted", bar.muted_lanes)
                } else {
                    "arr.".into()
                };
                let max_body_c = (rest.w / body_cw).floor().max(2.0) as usize;
                dl.text(
                    Rect::new(rest.x, cy, rest.w, 14.0),
                    trim_label(&body_txt, max_body_c),
                    body_font,
                    bar.selected && bar.muted_lanes > 0,
                    body_color,
                    TextAlign::Left,
                );
            }
        }

        if let Some(pill_area) = bar_overflow_pill {
            if hidden_bars > 0 {
                let pr = Rect::new(
                    pill_area.x,
                    pill_area.y + (pill_area.h - 22.0).max(0.0) * 0.5,
                    pill_area.w,
                    22.0_f32.min(pill_area.h),
                );
                let (pbg, pborder, pfg) = theme.pill_colors(theme.accent.focus, false);
                dl.panel(
                    pr,
                    pbg,
                    pborder,
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.none,
                );
                dl.text(
                    pr,
                    format!("+{hidden_bars}"),
                    body_font,
                    true,
                    pfg,
                    TextAlign::Center,
                );
            }
        }

        // Event marker pills for the visible bar window with `+N` overflow counter.
        if events_area.h >= 18.0 && !view.events.is_empty() {
            let vis_events: Vec<(usize, &cadence_app::view::TakeEventMarker)> = view
                .events
                .iter()
                .filter_map(|ev| {
                    let b = ev.bar_offset.floor() as usize;
                    (b >= first && b < first + visible).then_some((b, ev))
                })
                .collect();
            let mut ex = events_area.x;
            for (idx, &(b, ev)) in vis_events.iter().enumerate() {
                let rem_after = vis_events.len().saturating_sub(idx + 1);
                let more_reserve = if rem_after > 0 { 38.0 } else { 0.0 };
                let avail = events_area.right() - ex - more_reserve;
                let raw_lbl = format!("B{:02} {}", b + 1, trim_label(&ev.label, 18));
                let full_pw = raw_lbl.chars().count() as f32 * body_cw + 12.0;
                if full_pw > avail && idx > 0 {
                    let hidden = vis_events.len() - idx;
                    let more_txt = format!("+{hidden}");
                    let mw = (more_txt.chars().count() as f32 * body_cw + 12.0)
                        .min((events_area.right() - ex).max(0.0));
                    if mw >= 22.0 {
                        let mr = Rect::new(ex, events_area.y + 3.0, mw, 17.0);
                        let (mbg, mborder, mfg) = theme.pill_colors(theme.accent.modulation, false);
                        dl.panel(
                            mr,
                            mbg,
                            mborder,
                            theme.radii.badge,
                            theme.stroke.hairline,
                            theme.glow.none,
                        );
                        dl.text(mr, more_txt, body_font, true, mfg, TextAlign::Center);
                    }
                    break;
                }
                let pw = full_pw.min((events_area.right() - ex - more_reserve).max(28.0));
                let max_lbl_c = ((pw - 10.0).max(0.0) / body_cw).floor().max(3.0) as usize;
                let lbl = trim_label(&raw_lbl, max_lbl_c);
                let pr = Rect::new(ex, events_area.y + 3.0, pw, 17.0);
                let col = if ev.is_edit {
                    theme.accent.warning_key
                } else {
                    theme.accent.modulation
                };
                let (pbg, pborder, pfg) = theme.pill_colors(col, false);
                dl.panel(
                    pr,
                    pbg,
                    pborder,
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.none,
                );
                dl.text(
                    pr.inset(5.0, 0.0),
                    lbl,
                    body_font,
                    false,
                    pfg,
                    TextAlign::Left,
                );
                ex += pw + 5.0;
            }
        }

        let footer_text = if view.recovery_required {
            "Take held in memory · choose a save location".to_owned()
        } else if view.visual_selecting {
            match view.mark_range {
                Some((start, end)) => format!("Selection  ·  bars {}–{}", start + 1, end + 1),
                None => format!("Selection  ·  bar {}", view.cursor_bar + 1),
            }
        } else {
            format!("Bar {} of {}", view.cursor_bar + 1, view.total_bars)
        };
        let (label, hit) = if view.recovery_required {
            ("Save Take…", TakeHit::SaveAs)
        } else if view.take_armed {
            ("■ Disarm", TakeHit::ArmToggle)
        } else {
            ("● Arm Take", TakeHit::ArmToggle)
        };
        let emphasized = view.take_armed || view.recovery_required;
        let button_font = theme.font.caption;
        let button_width = (label.chars().count() as f32 * theme.char_width(button_font) + 14.0)
            .clamp(theme.scale_px(68.0), theme.scale_px(116.0));
        let (footer_text_r, button_rect) =
            if view.recovery_required || footer.w >= button_width + 48.0 {
                let (left, right) = footer.split_right(button_width.min(footer.w));
                (
                    Rect::new(left.x, left.y, (left.w - 8.0).max(0.0), left.h),
                    Some(Rect::new(
                        right.x,
                        right.y + 1.0,
                        right.w,
                        (right.h - 2.0).max(14.0),
                    )),
                )
            } else {
                (footer, None)
            };
        let max_footer_c = (footer_text_r.w / theme.char_width(theme.font.small))
            .floor()
            .max(0.0) as usize;
        dl.text(
            footer_text_r,
            trim_label(&footer_text, max_footer_c),
            theme.font.small,
            view.visual_selecting,
            if view.recovery_required {
                theme.accent.alert
            } else if view.visual_selecting {
                theme.accent.warning_key
            } else {
                theme.text.muted
            },
            TextAlign::Left,
        );
        if let Some(btn_r) = button_rect {
            let btn_accent = if emphasized {
                theme.accent.alert
            } else {
                theme.accent.warning_key
            };
            let (bg, border, fg) = theme.pill_colors(btn_accent, emphasized);
            dl.panel(
                btn_r,
                bg,
                border,
                theme.radii.badge,
                theme.stroke.hairline,
                if emphasized {
                    theme.glow.active
                } else {
                    theme.glow.none
                },
            );
            dl.text(btn_r, label, button_font, true, fg, TextAlign::Center);
            dl.push_hit_rect(btn_r, HitTarget::Take(hit));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::TakeBarSummary;

    fn sample_bar(idx: usize, selected: bool, in_mark: bool, muted_lanes: usize) -> TakeBarSummary {
        TakeBarSummary {
            take_bar: idx + 1,
            song_bar: Some(idx + 1),
            in_loop: false,
            overrides: Vec::new(),
            edited: idx == 1,
            muted_lanes,
            selected,
            in_mark,
        }
    }

    fn sample_take_view(
        take_armed: bool,
        active_recording: bool,
        visual_selecting: bool,
    ) -> TakeDeckView {
        TakeDeckView {
            take_armed,
            active_recording,
            take_capped: false,
            recovery_required: false,
            visual_selecting,
            empty: false,
            title: "Midnight Pulse".into(),
            total_bars: 4,
            cursor_bar: 1,
            mark_range: Some((1, 2)),
            bars: vec![
                sample_bar(0, false, false, 0),
                sample_bar(1, true, true, 1),
                sample_bar(2, false, true, 0),
                sample_bar(3, false, false, 0),
            ],
            events: Vec::new(),
        }
    }

    #[test]
    fn failed_take_offers_save_instead_of_rearming() {
        let mut view = sample_take_view(true, false, false);
        view.recovery_required = true;
        let area = Rect::new(0.0, 0.0, 420.0, 180.0);
        let mut dl = DisplayList::new(area.w, area.h, 1.0);
        draw_take(
            &mut dl,
            area,
            &view,
            true,
            UiModeKind::Normal,
            &Theme::cadence_dark(),
        );
        assert!(dl
            .hits()
            .find_target(HitTarget::Take(TakeHit::SaveAs))
            .is_some());
        assert!(dl
            .hits()
            .find_target(HitTarget::Take(TakeHit::ArmToggle))
            .is_none());
        assert!(dl.base.texts.iter().any(|text| text.text == "Save Take…"));
        assert!(!dl
            .base
            .texts
            .iter()
            .any(|text| text.text.contains("SEALED")));
    }

    #[test]
    fn take_footer_reflects_live_arm_and_disarm_state() {
        let theme = Theme::cadence_dark();
        let area = Rect::new(0.0, 0.0, 1000.0, 260.0);

        let recording = sample_take_view(true, true, false);
        let mut dl_rec = DisplayList::new(area.w, area.h, 1.0);
        draw_take(
            &mut dl_rec,
            area,
            &recording,
            true,
            UiModeKind::Normal,
            &theme,
        );
        assert_eq!(dl_rec.current_clip(), dl_rec.viewport);
        assert!(dl_rec
            .hits()
            .find_target(HitTarget::Take(TakeHit::ArmToggle))
            .is_some());
        assert!(dl_rec.base.texts.iter().any(|t| t.text == "■ Disarm"));
        assert!(!dl_rec.base.texts.iter().any(|t| t.text == "● Arm Take"));

        let armed_sealed = sample_take_view(true, false, false);
        let mut dl_arm = DisplayList::new(area.w, area.h, 1.0);
        draw_take(
            &mut dl_arm,
            area,
            &armed_sealed,
            true,
            UiModeKind::Normal,
            &theme,
        );
        assert!(dl_arm.base.texts.iter().any(|t| t.text == "■ Disarm"));

        let disarmed = sample_take_view(false, false, false);
        let mut dl_off = DisplayList::new(area.w, area.h, 1.0);
        draw_take(
            &mut dl_off,
            area,
            &disarmed,
            true,
            UiModeKind::Normal,
            &theme,
        );
        assert!(dl_off.base.texts.iter().any(|t| t.text == "● Arm Take"));
        assert!(!dl_off.base.texts.iter().any(|t| t.text == "■ Disarm"));

        let visual = sample_take_view(true, true, true);
        let mut dl_vis = DisplayList::new(area.w, area.h, 1.0);
        draw_take(&mut dl_vis, area, &visual, true, UiModeKind::Normal, &theme);
        assert!(dl_vis
            .base
            .texts
            .iter()
            .any(|t| t.text == "Selection  ·  bars 2–3"));
    }

    #[test]
    fn selected_and_marked_take_bars_maintain_high_text_contrast_across_themes() {
        let area = Rect::new(0.0, 0.0, 900.0, 240.0);
        for theme in [
            Theme::cadence_dark(),
            Theme::midnight_neon(),
            Theme::studio_light(),
        ] {
            for visual in [false, true] {
                let view = sample_take_view(true, true, visual);
                let mut dl = DisplayList::new(area.w, area.h, 1.0);
                draw_take(&mut dl, area, &view, true, UiModeKind::Normal, &theme);
                assert_eq!(dl.current_clip(), dl.viewport);

                let sel_accent = if visual {
                    theme.accent.warning_key
                } else {
                    theme.accent.focus
                };
                let sel_bg = theme.tint_surface(sel_accent, 0.72);
                let mark_accent = if visual {
                    theme.accent.warning_key
                } else {
                    theme.accent.routing
                };
                let mark_bg = theme.tint_surface(mark_accent, 0.48);

                let sel_hdr = dl
                    .base
                    .texts
                    .iter()
                    .find(|t| t.text == "02 B02")
                    .expect("selected bar header");
                let sel_body = dl
                    .base
                    .texts
                    .iter()
                    .find(|t| t.text == "1 muted")
                    .expect("selected bar muted label");
                assert_ne!(sel_body.color, theme.text.muted);
                assert!(
                    Theme::contrast_ratio(sel_hdr.color, sel_bg) >= 7.0,
                    "{} visual={visual}: selected header contrast too low",
                    theme.name
                );
                assert!(
                    Theme::contrast_ratio(sel_body.color, sel_bg) >= 7.0,
                    "{} visual={visual}: selected body contrast too low",
                    theme.name
                );

                let mark_hdr = dl
                    .base
                    .texts
                    .iter()
                    .find(|t| t.text == "03 B03")
                    .expect("marked bar header");
                let mark_body = dl
                    .base
                    .texts
                    .iter()
                    .find(|t| t.text == "arr." && (t.rect.x - mark_hdr.rect.x).abs() < 1.0)
                    .expect("marked bar body");
                assert_ne!(mark_body.color, theme.text.muted);
                assert!(
                    Theme::contrast_ratio(mark_hdr.color, mark_bg) >= 7.0,
                    "{} visual={visual}: marked header contrast too low",
                    theme.name
                );
                assert!(
                    Theme::contrast_ratio(mark_body.color, mark_bg) >= 4.5,
                    "{} visual={visual}: marked body contrast too low",
                    theme.name
                );
            }
        }
    }

    #[test]
    fn take_narrow_columns_trim_labels_and_emit_overflow_counters_for_bars_overrides_and_events() {
        use cadence_app::view::TakeEventMarker;

        let theme = Theme::cadence_dark();
        let mut bars: Vec<TakeBarSummary> =
            (0..16).map(|i| sample_bar(i, i == 0, false, 0)).collect();
        bars[0].overrides = vec![
            (0, "SuperLongLeadVariationA".into()),
            (1, "BassAcidBreakB".into()),
            (2, "PercussionFillC".into()),
            (3, "PadLiftD".into()),
            (4, "ArpShimmerE".into()),
            (5, "SubDropF".into()),
        ];
        let events: Vec<TakeEventMarker> = (0..10)
            .map(|i| TakeEventMarker {
                bar_offset: 0.0,
                label: format!("LiveEvent#{i:02}_LongLabel"),
                is_edit: i % 2 == 0,
            })
            .collect();
        let view = TakeDeckView {
            take_armed: true,
            active_recording: false,
            take_capped: false,
            recovery_required: false,
            visual_selecting: false,
            empty: false,
            title: "Live Jam".into(),
            total_bars: bars.len(),
            cursor_bar: 0,
            mark_range: None,
            bars,
            events,
        };
        let narrow = Rect::new(0.0, 0.0, 420.0, 180.0);
        let mut dl = DisplayList::new(narrow.w, narrow.h, 1.0);
        draw_take(&mut dl, narrow, &view, true, UiModeKind::Normal, &theme);
        assert_eq!(dl.current_clip(), dl.viewport);

        let texts: Vec<&str> = dl.base.texts.iter().map(|t| t.text.as_str()).collect();
        assert!(
            texts.iter().any(|t| t.starts_with('+') && t.len() >= 2),
            "narrow Take deck must emit +N overflow counters, got: {texts:?}"
        );
        // Count distinct `+` overflow counters (bars + overrides + events -> at least 3).
        let plus_badges = texts.iter().filter(|t| t.starts_with('+')).count();
        assert!(
            plus_badges >= 3,
            "expected +N counters for overflowing bars, overrides, and events (got {plus_badges}): {texts:?}"
        );
        assert!(
            !texts.contains(&"SuperLongLeadVariationA"),
            "long override name must be trimmed to fit narrow bar card"
        );
    }
}
