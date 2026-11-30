//! GPU Take deck (`gt`): horizontal bar-by-bar strip of an explicitly armed take,
//! showing heard song bars, loop passes, glowing live overrides, mid-take edits,
//! Vim-style `v` visual range selection, `X` discard, and one-key `k`/`Enter` Keep.
use crate::chrome::{draw_deck_frame, DeckFrameSpec};
use crate::display::{trim_label, DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use cadence_app::view::{TakeDeckView, UiModeKind};

pub fn draw_take(
    dl: &mut DisplayList,
    area: Rect,
    view: &TakeDeckView,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    let badge = if view.empty {
        if view.take_armed {
            "TAKE ARM · Space starts recording".into()
        } else {
            "UNARMED · tr arms take recording".into()
        }
    } else {
        let rec = if view.take_capped {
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
    let accent = if view.active_recording {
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
    dl.push_clip(inner);

    if view.empty {
        dl.text(
            inner.inset(12.0, 12.0),
            if view.take_armed {
                "Take recording is armed. Press Space to record your performance, or tr to disarm."
            } else {
                "Take recording is unarmed by default. Press tr to arm before pressing Space."
            },
            theme.font.body,
            false,
            theme.text.muted,
            TextAlign::Left,
        );
        dl.pop_clip();
        return;
    }

    let (body, footer) = inner.split_bottom(22.0);
    let (bars_area, events_area) = if body.h >= 86.0 {
        body.split_bottom(24.0)
    } else {
        (body, Rect::new(body.x, body.bottom(), body.w, 0.0))
    };

    // Horizontal scrolling bar cards centered on cursor_bar.
    let card_w = (bars_area.w / 12.0).clamp(58.0, 108.0);
    let gap = 4.0;
    let visible = ((bars_area.w + gap) / (card_w + gap)).floor().max(1.0) as usize;
    let half = visible / 2;
    let max_first = view.total_bars.saturating_sub(visible);
    let first = view.cursor_bar.saturating_sub(half).min(max_first);

    for (vis_idx, bar) in view.bars.iter().skip(first).take(visible).enumerate() {
        let x = bars_area.x + vis_idx as f32 * (card_w + gap);
        let r = Rect::new(x, bars_area.y + 2.0, card_w, (bars_area.h - 6.0).max(24.0));
        let (bg, border, border_w, glow) = if bar.selected {
            let sel_accent = if view.visual_selecting {
                theme.accent.warning_key
            } else {
                theme.accent.focus
            };
            (
                theme.surface.recessed.mix(sel_accent, 0.20),
                sel_accent,
                1.6,
                0.14,
            )
        } else if bar.in_mark {
            let mark_accent = if view.visual_selecting {
                theme.accent.warning_key
            } else {
                theme.accent.routing
            };
            (
                theme.surface.recessed.mix(mark_accent, 0.12),
                mark_accent,
                1.0,
                0.08,
            )
        } else if !bar.overrides.is_empty() {
            (
                theme.surface.recessed.mix(theme.accent.override_bar, 0.08),
                theme.accent.override_bar.with_alpha(0.55),
                1.0,
                0.0,
            )
        } else {
            (theme.surface.recessed, theme.border.subtle, 1.0, 0.0)
        };
        dl.panel(r, bg, border, theme.radii.pill, border_w, glow);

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
        dl.text(
            hdr_text_rect,
            hdr_lbl,
            theme.font.small - 0.5,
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

        // Active live overrides inside this bar.
        let mut cy = rest.y + 2.0;
        let max_c = (rest.w / theme.char_width(theme.font.small - 1.0)) as usize;
        for (lane_idx, part_name) in bar.overrides.iter().take(2) {
            if cy + 14.0 > r.bottom() - 2.0 {
                break;
            }
            let chip = Rect::new(rest.x, cy, rest.w, 14.0);
            let col = theme.track_color(*lane_idx);
            dl.panel(
                chip,
                theme.surface.recessed.mix(col, 0.20),
                col.with_alpha(0.75),
                2.0,
                1.0,
                0.0,
            );
            dl.text(
                chip.inset(3.0, 0.0),
                trim_label(part_name, max_c),
                theme.font.small - 1.0,
                true,
                theme.text.primary,
                TextAlign::Left,
            );
            cy += 16.0;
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
            dl.text(
                Rect::new(rest.x, cy, rest.w, 14.0),
                if bar.muted_lanes > 0 {
                    format!("{} muted", bar.muted_lanes)
                } else {
                    "arr.".into()
                },
                theme.font.small - 1.0,
                bar.selected && bar.muted_lanes > 0,
                body_color,
                TextAlign::Left,
            );
        }
    }

    // Event marker pills for the visible bar window.
    if events_area.h >= 18.0 && !view.events.is_empty() {
        let mut ex = events_area.x;
        let cw = theme.char_width(theme.font.small - 1.0);
        for ev in &view.events {
            let b = ev.bar_offset.floor() as usize;
            if b < first || b >= first + visible {
                continue;
            }
            let lbl = format!("B{:02} {}", b + 1, trim_label(&ev.label, 18));
            let pw = lbl.chars().count() as f32 * cw + 12.0;
            if ex + pw > events_area.right() {
                break;
            }
            let pr = Rect::new(ex, events_area.y + 3.0, pw, 17.0);
            let col = if ev.is_edit {
                theme.accent.warning_key
            } else {
                theme.accent.modulation
            };
            dl.panel(
                pr,
                col.with_alpha(0.16),
                col.with_alpha(0.65),
                theme.radii.badge,
                1.0,
                0.0,
            );
            dl.text(
                pr.inset(5.0, 0.0),
                lbl,
                theme.font.small - 1.0,
                false,
                col,
                TextAlign::Left,
            );
            ex += pw + 5.0;
        }
    }

    let tr_hint = if view.active_recording || view.take_armed {
        "tr disarm"
    } else {
        "tr arm"
    };
    let footer_text = if view.visual_selecting {
        "VISUAL  ·  h/l extend range  ·  v lock  ·  Enter/Alt+c keep  ·  Esc clear".into()
    } else {
        format!(
            "h/l bar  ·  v mark  ·  Enter/Alt+c keep  ·  Ctrl+s save  ·  Ctrl+Shift+s save as  ·  o load  ·  x clear  ·  X discard  ·  {tr_hint}"
        )
    };
    dl.text(
        footer,
        footer_text,
        theme.font.small,
        view.visual_selecting,
        if view.visual_selecting {
            theme.accent.warning_key
        } else {
            theme.text.muted
        },
        TextAlign::Left,
    );
    dl.pop_clip();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Color;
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

    fn relative_luminance(c: Color) -> f32 {
        let [r, g, b, _] = c.to_linear();
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    fn contrast_ratio(a: Color, b: Color) -> f32 {
        let l1 = relative_luminance(a);
        let l2 = relative_luminance(b);
        (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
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
            .base
            .texts
            .iter()
            .any(|t| t.text.ends_with("tr disarm")));
        assert!(!dl_rec.base.texts.iter().any(|t| t.text.ends_with("tr arm")));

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
        assert!(dl_arm
            .base
            .texts
            .iter()
            .any(|t| t.text.ends_with("tr disarm")));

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
        assert!(dl_off.base.texts.iter().any(|t| t.text.ends_with("tr arm")));
        assert!(!dl_off
            .base
            .texts
            .iter()
            .any(|t| t.text.ends_with("tr disarm")));

        let visual = sample_take_view(true, true, true);
        let mut dl_vis = DisplayList::new(area.w, area.h, 1.0);
        draw_take(&mut dl_vis, area, &visual, true, UiModeKind::Normal, &theme);
        assert!(dl_vis
            .base
            .texts
            .iter()
            .any(|t| t.text.starts_with("VISUAL")));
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
                let sel_bg = theme.surface.recessed.mix(sel_accent, 0.20);
                let mark_accent = if visual {
                    theme.accent.warning_key
                } else {
                    theme.accent.routing
                };
                let mark_bg = theme.surface.recessed.mix(mark_accent, 0.12);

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
                    contrast_ratio(sel_hdr.color, sel_bg) >= 7.0,
                    "{} visual={visual}: selected header contrast too low",
                    theme.name
                );
                assert!(
                    contrast_ratio(sel_body.color, sel_bg) >= 7.0,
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
                    contrast_ratio(mark_hdr.color, mark_bg) >= 7.0,
                    "{} visual={visual}: marked header contrast too low",
                    theme.name
                );
                assert!(
                    contrast_ratio(mark_body.color, mark_bg) >= 4.5,
                    "{} visual={visual}: marked body contrast too low",
                    theme.name
                );
            }
        }
    }
}
