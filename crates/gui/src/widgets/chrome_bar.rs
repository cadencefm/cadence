//! Top transport/telemetry chrome bar (`ChromeBarView`) and bottom contextual chord-hints bar.

use crate::canvas::waveform::draw_oscilloscope_box;
use crate::display::{DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use crate::widgets::primitives::{
    draw_mono_text, draw_pill, draw_safe_tag, measure_pill_width, mono_text_width, PillStyle,
};
use crate::widgets::studio::{MeterOrientation, StereoMeter};
use cadence_app::view::{ChromeBarView, WorkspaceView};
use cadence_core::dsp::format_gain_db;

pub const TOP_CHROME_H: f32 = 36.0;
pub const BOTTOM_CHROME_H: f32 = 28.0;

/// Render the top workspace transport, section/pass, registers, CPU, and Master L/R bar.
pub fn draw_top_chrome_bar(dl: &mut DisplayList, rect: Rect, view: &WorkspaceView, theme: &Theme) {
    if rect.is_empty() {
        return;
    }
    dl.with_clip(rect, |dl| {
        dl.fill(rect, theme.surface.header);
        dl.fill(
            Rect::new(rect.x, rect.bottom() - 1.0, rect.w, 1.0),
            theme.border.hairline,
        );

        let chrome: &ChromeBarView = &view.chrome;
        let pill_h = (rect.h - 12.0).clamp(18.0, 24.0);
        let pill_y = rect.y + (rect.h - pill_h) * 0.5;

        // 1. Right-aligned telemetry & registers laid out right-to-left so left items never collide.
        let mut rx = rect.right() - 10.0;

        if let Some([peak_l, peak_r]) = chrome.master_peak {
            let max_pk = peak_l.max(peak_r);
            let db_str = if chrome.master_clipped {
                "CLIP".to_string()
            } else {
                format_gain_db(max_pk)
            };
            let db_w = mono_text_width(&db_str, theme.font.small, theme).max(52.0);
            rx -= db_w;
            let db_col = if chrome.master_clipped {
                theme.meter.clip
            } else if max_pk > 1.0 {
                theme.meter.hot
            } else {
                theme.text.secondary
            };
            draw_mono_text(
                dl,
                Rect::new(rx, pill_y, db_w, pill_h),
                &db_str,
                theme.font.small,
                chrome.master_clipped,
                db_col,
                TextAlign::Right,
                theme,
            );

            let meter_w = 88.0;
            rx -= meter_w + 6.0;
            let meter_h = 15.0;
            let top_y = rect.y + (rect.h - meter_h) * 0.5;
            StereoMeter::new([peak_l, peak_r], [peak_l, peak_r])
                .hot(max_pk > 1.0)
                .clipped(chrome.master_clipped)
                .orientation(MeterOrientation::Horizontal)
                .channel_gap(3.0)
                .draw(dl, Rect::new(rx, top_y, meter_w, meter_h), theme);
            rx -= 8.0;

            if chrome.master_waveform.len() >= 8 && rx - 70.0 > rect.x + 420.0 {
                let scope_w = 64.0;
                let scope_h = (rect.h - 14.0).clamp(16.0, 22.0);
                rx -= scope_w;
                let scope_col = if chrome.audition_node.is_some() {
                    theme.accent.audition
                } else {
                    theme.accent.playhead
                };
                draw_oscilloscope_box(
                    dl,
                    Rect::new(rx, rect.y + (rect.h - scope_h) * 0.5, scope_w, scope_h),
                    &chrome.master_waveform,
                    1.4,
                    scope_col,
                    theme,
                );
                rx -= 8.0;
            }
        }

        if let Some(cpu) = chrome.cpu_load {
            let pct = (cpu * 100.0).round().clamp(0.0, 999.0) as u32;
            let label = format!("CPU {pct}%");
            let style = if cpu > 0.80 {
                PillStyle::badge(theme.accent.alert, theme)
            } else {
                PillStyle::subtle(theme)
            };
            let w = measure_pill_width(&label, style, theme);
            if rx - w > rect.x + 360.0 {
                rx -= w;
                draw_pill(dl, Rect::new(rx, pill_y, w, pill_h), &label, style, theme);
                rx -= 6.0;
            }
        }

        let mut push_right_badge = |label: &str, style: PillStyle| {
            let w = measure_pill_width(label, style, theme);
            if rx - w > rect.x + 340.0 {
                rx -= w;
                draw_pill(dl, Rect::new(rx, pill_y, w, pill_h), label, style, theme);
                rx -= 6.0;
            }
        };

        if let Some(learn) = &chrome.midi_learn_badge {
            push_right_badge(learn, PillStyle::badge(theme.accent.modulation, theme));
        }
        if chrome.any_solo {
            push_right_badge(
                "SOLO",
                PillStyle::solid_accent(theme.accent.warning_key, 0.35, theme),
            );
        }
        if chrome.audition_node.is_some() {
            push_right_badge("AUDITION", PillStyle::badge(theme.accent.audition, theme));
        }
        if let Some(yank) = &chrome.yank_register {
            let lbl = format!("YANK · {yank}");
            push_right_badge(&lbl, PillStyle::badge(theme.badges.inline_chain, theme));
        }
        if let Some(cord) = &chrome.cord_register {
            let lbl = format!("CORD · {cord}");
            push_right_badge(&lbl, PillStyle::badge(theme.accent.edit, theme));
        }

        // 2. Left-aligned mode, project title, transport, tempo/meter, and active section/pass.
        let mut lx = rect.x + 10.0;
        let mode_accent = match view.mode_badge {
            "RADIAL" | "SHEET" => theme.accent.edit,
            "JAM" => theme.accent.jam,
            _ => theme.accent.focus,
        };
        let mode_glow = match view.mode_badge {
            "RADIAL" | "SHEET" => theme.glow.edit_border,
            "JAM" => theme.glow.jam_border,
            _ => theme.glow.focus_border,
        };
        let mode_style = PillStyle::solid_accent(mode_accent, mode_glow * 0.5, theme);
        let mode_w = measure_pill_width(view.mode_badge, mode_style, theme);
        draw_pill(
            dl,
            Rect::new(lx, pill_y, mode_w, pill_h),
            view.mode_badge,
            mode_style,
            theme,
        );
        lx += mode_w + 8.0;

        // Transport Play/Stop pill + BPM + Time Signature.
        let (play_lbl, play_style) = if chrome.playing {
            (
                "▸ PLAY",
                PillStyle::solid_accent(theme.accent.playhead, theme.glow.playhead * 0.5, theme),
            )
        } else {
            ("▪ STOP", PillStyle::subtle(theme))
        };
        let play_w = measure_pill_width(play_lbl, play_style, theme);
        draw_pill(
            dl,
            Rect::new(lx, pill_y, play_w, pill_h),
            play_lbl,
            play_style,
            theme,
        );
        lx += play_w + 6.0;

        if chrome.record_armed {
            let rec_style =
                PillStyle::solid_accent(theme.accent.alert, theme.glow.clip * 0.6, theme);
            let rec_w = measure_pill_width("● REC", rec_style, theme);
            draw_pill(
                dl,
                Rect::new(lx, pill_y, rec_w, pill_h),
                "● REC",
                rec_style,
                theme,
            );
            lx += rec_w + 6.0;
        }

        let tempo_lbl = format!(
            "{:.1} BPM · {}/{}",
            chrome.bpm, chrome.meter.numerator, chrome.meter.denominator
        );
        let tempo_style = PillStyle::subtle(theme);
        let tempo_w = measure_pill_width(&tempo_lbl, tempo_style, theme);
        if lx + tempo_w < rx - 20.0 {
            draw_pill(
                dl,
                Rect::new(lx, pill_y, tempo_w, pill_h),
                &tempo_lbl,
                tempo_style,
                theme,
            );
            lx += tempo_w + 6.0;
        }

        let sec_lbl = format!(
            "§ {} · {}",
            chrome.active_section_name, chrome.active_pass_label
        );
        let sec_style = PillStyle::badge(theme.badges.target_section, theme);
        let sec_w = measure_pill_width(&sec_lbl, sec_style, theme).min((rx - lx - 90.0).max(0.0));
        if sec_w >= 64.0 {
            draw_pill(
                dl,
                Rect::new(lx, pill_y, sec_w, pill_h),
                &sec_lbl,
                sec_style,
                theme,
            );
            lx += sec_w + 6.0;
        }

        if chrome.vamp_enabled && lx + 56.0 < rx {
            let st = PillStyle::badge(theme.accent.warning_key, theme);
            let w = measure_pill_width("VAMP", st, theme);
            draw_pill(dl, Rect::new(lx, pill_y, w, pill_h), "VAMP", st, theme);
            lx += w + 6.0;
        }
        if chrome.follow_enabled && lx + 64.0 < rx {
            let st = PillStyle::badge(theme.accent.focus, theme);
            let w = measure_pill_width("FOLLOW", st, theme);
            draw_pill(dl, Rect::new(lx, pill_y, w, pill_h), "FOLLOW", st, theme);
            lx += w + 8.0;
        }

        // Project Title + dirty marker + revision fill the remaining center-left span cleanly.
        let avail_title_w = (rx - lx - 6.0).max(0.0);
        if avail_title_w >= 48.0 {
            let dirty_mark = if chrome.dirty { " ●" } else { "" };
            let title_str = format!("{}{}  [r{}]", chrome.title, dirty_mark, chrome.revision);
            draw_mono_text(
                dl,
                Rect::new(lx, pill_y, avail_title_w, pill_h),
                &title_str,
                theme.font.body,
                true,
                if chrome.dirty {
                    theme.accent.warning_key
                } else {
                    theme.text.primary
                },
                TextAlign::Left,
                theme,
            );
        }
    });
}

/// Render the bottom contextual chord-hints & status-banner bar.
pub fn draw_bottom_hints_bar(
    dl: &mut DisplayList,
    rect: Rect,
    view: &WorkspaceView,
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }
    dl.with_clip(rect, |dl| {
        dl.fill(rect, theme.surface.header);
        dl.fill(
            Rect::new(rect.x, rect.y, rect.w, 1.0),
            theme.border.hairline,
        );

        let mut x = rect.x + 10.0;
        let tag_h = (rect.h - 8.0).clamp(16.0, 20.0);
        let tag_y = rect.y + (rect.h - tag_h) * 0.5;

        if let Some(banner) = &view.status_banner {
            let st = PillStyle::badge(theme.accent.warning_key, theme);
            let max_bw = (rect.w * 0.36).max(120.0);
            let bw = measure_pill_width(banner, st, theme).min(max_bw);
            draw_pill(dl, Rect::new(x, tag_y, bw, tag_h), banner, st, theme);
            x += bw + 12.0;
        }

        if view.show_key_hints {
            let hints: &[(&str, &str)] = match view.mode_badge {
                "SHEET" => &[
                    ("1..9", "Tabs"),
                    ("j/k", "Row"),
                    ("h/l", "Adjust"),
                    ("Tag", "Jump"),
                    ("Tab", "Scope"),
                    ("Esc", "Close"),
                ],
                "RADIAL" => &[
                    ("Tag", "Select"),
                    ("h/l", "Ring"),
                    ("k/j", "Sculpt"),
                    ("=", "Exact"),
                    ("W", "Bind"),
                    ("Bksp", "Reset"),
                    ("Esc", "Done"),
                ],
                "JAM" => &[
                    ("z..m,", "Chromatic"),
                    ("1..8", "Degrees"),
                    ("</>", "Octave"),
                    ("-/=", "Vel"),
                    ("'", "Accent"),
                    ("Tab", "Rig"),
                    (";", "Exit"),
                ],
                "DRAWER" => &[
                    ("hjkl", "Cursor"),
                    ("Enter", "Toggle"),
                    ("e", "Sculpt"),
                    ("Tab", "Cluster"),
                    ("o", "Close"),
                    ("Space", "Play"),
                ],
                _ => &[
                    ("hjkl", "Roam"),
                    ("Enter", "Commit/Open"),
                    ("f", "Flash"),
                    ("e", "Sculpt"),
                    ("w", "Wire"),
                    ("a", "Attach"),
                    ("z", "Group"),
                    ("g", "Go"),
                    (";", "Jam"),
                    ("?", "Help"),
                ],
            };

            let accent = match view.mode_badge {
                "RADIAL" | "SHEET" => theme.accent.edit,
                "JAM" => theme.accent.jam,
                _ => theme.accent.focus,
            };
            let limit_x = rect.right() - 10.0;
            for &(key, desc) in hints {
                let desc_w = mono_text_width(desc, theme.font.small, theme);
                let est_tag_w =
                    (mono_text_width(key, theme.font.small, theme) + 10.0).max(tag_h + 2.0);
                if x + est_tag_w + 5.0 + desc_w > limit_x {
                    break;
                }
                let used_tag = draw_safe_tag(dl, x, tag_y, tag_h, key, false, accent, theme);
                x += used_tag + 5.0;
                draw_mono_text(
                    dl,
                    Rect::new(x, tag_y, desc_w, tag_h),
                    desc,
                    theme.font.small,
                    false,
                    theme.text.secondary,
                    TextAlign::Left,
                    theme,
                );
                x += desc_w + 12.0;
            }
        }
    });
}
