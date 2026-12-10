//! Top transport chrome bar, deck frames, breadcrumb trail, and bottom mode/hints/status strip.
use crate::decks::output::dsp_cpu_color;
use crate::display::{DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{ChromeHit, HitTarget};
use crate::theme::{Color, Theme};
use crate::widgets::layout_stack::{ShedRule, SheddingRow, VStack};
use crate::widgets::primitives::draw_glass_top_sheen;
use crate::widgets::studio::{MeterOrientation, StereoMeter};
use cadence_app::layout::{DeckKind, DropZone, SplitAxis, TileId, WorkspacePreset};
use cadence_app::view::{CapturePhase, ChromeModeBadgeTone, ChromeView, FollowMode, UiModeKind};

fn trim_to_width(text: &str, width: f32, font_size: f32, theme: &Theme) -> String {
    let cw = theme.char_width(font_size).max(1.0);
    let max_chars = (width / cw).floor().max(0.0) as usize;
    crate::display::trim_label(text, max_chars)
}

#[allow(clippy::too_many_arguments)]
fn draw_chrome_pill(
    dl: &mut DisplayList,
    row: Rect,
    cursor_x: &mut f32,
    max_right: f32,
    small_cw: f32,
    label: &str,
    accent: Color,
    glow: f32,
    theme: &Theme,
) -> Option<Rect> {
    let w = (label.chars().count() as f32 * small_cw + 16.0).max(48.0);
    if *cursor_x + w > max_right {
        return None;
    }
    let rect = Rect::new(*cursor_x, row.y + 2.0, w, row.h - 4.0);
    let (fill, _, fg) = theme.pill_colors(accent, false);
    dl.panel(
        rect,
        fill,
        theme.focus_ring(accent),
        theme.radii.pill,
        1.0,
        glow,
    );
    dl.text(
        rect.inset(6.0, 0.0),
        label,
        theme.font.small,
        true,
        fg,
        TextAlign::Center,
    );
    *cursor_x += w + 8.0;
    Some(rect)
}

pub fn draw_header(
    dl: &mut DisplayList,
    area: Rect,
    chrome: &ChromeView,
    active_preset: Option<WorkspacePreset>,
    theme: &Theme,
) {
    if area.is_empty() {
        return;
    }
    dl.with_clip(area, |dl| {
        let header_bot = theme.surface.recessed;
        dl.quad_full(area, QuadStyle::gradient(theme.surface.header, header_bot));
        // Crisp 1px hairline separator below header.
        dl.fill(
            Rect::new(area.x, area.bottom() - 1.0, area.w, 1.0),
            theme.border.hairline,
        );

        let inner = area.inset(12.0, 5.0);
        let row1_h = (inner.h * 0.5).floor().max(16.0);
        let mut header_rows = VStack::new(inner, 0.0);
        let row1 = header_rows.take(row1_h);
        let row2 = header_rows.take_remaining();

        // Row 1: Left title | Center workspace preset pills (+ Tile) | Right audio status & follow.
        let small_cw = theme.char_width(theme.font.small).max(1.0);
        let follow_color = match chrome.follow_mode {
            FollowMode::Off => theme.text.muted,
            FollowMode::Active => theme.accent.playhead,
            FollowMode::Suspended => theme.accent.warning_key,
        };
        let follow_w =
            (chrome.follow_mode.label().chars().count() as f32 * small_cw + 22.0).max(132.0);
        let follow_rect = Rect::new(
            row1.right() - follow_w,
            row1.y + 1.0,
            follow_w,
            (row1.h - 2.0).max(12.0),
        );
        let (follow_bg, follow_border, follow_fg) = if chrome.follow_mode == FollowMode::Off {
            (
                theme.surface.recessed,
                theme.border.subtle,
                theme.text.muted,
            )
        } else {
            let (bg, border, fg) = theme.pill_colors(follow_color, false);
            (bg, border, fg)
        };
        dl.panel(
            follow_rect,
            follow_bg,
            follow_border,
            theme.radii.badge,
            1.0,
            if chrome.follow_mode == FollowMode::Active {
                0.12
            } else {
                0.0
            },
        );
        dl.text(
            follow_rect.inset(6.0, 0.0),
            chrome.follow_mode.label(),
            theme.font.small,
            true,
            follow_fg,
            TextAlign::Center,
        );
        dl.push_hit_rect(follow_rect, HitTarget::Chrome(ChromeHit::FollowToggle));

        let health_pill: Option<(String, Color, f32)> = if chrome.audio_health.failed {
            Some((
                "!AUDIO ERR".into(),
                theme.accent.alert,
                theme.glow.clip * 0.45,
            ))
        } else if chrome.audio_health.overloaded {
            Some(("!OVERLOAD".into(), theme.accent.warning_key, 0.28))
        } else if chrome.audio_health.xrun_count > 0 {
            Some((
                format!("XRUN {}", chrome.audio_health.xrun_count),
                theme.accent.warning_key,
                0.16,
            ))
        } else {
            None
        };
        let health_reserve = if let Some((label, accent, glow)) = health_pill {
            let pfont = theme.font.small - 1.0;
            let pw =
                (label.chars().count() as f32 * theme.char_width(pfont) + 16.0).clamp(64.0, 140.0);
            let prect = Rect::new(
                follow_rect.x - pw - 8.0,
                row1.y + 1.0,
                pw,
                (row1.h - 2.0).max(12.0),
            );
            let (bg, _, fg) = theme.pill_colors(accent, false);
            dl.panel(
                prect,
                bg,
                theme.focus_ring(accent),
                theme.radii.badge,
                1.0,
                glow,
            );
            dl.text(prect, label, pfont, true, fg, TextAlign::Center);
            pw + 10.0
        } else {
            0.0
        };

        // Centered workspace preset pills (`Compose | Sound Design | Mix | Song Map` + `+ Tile`).
        let pill_font = (theme.font.small - 0.5).max(9.0);
        let pill_cw = theme.char_width(pill_font).max(1.0);
        let pill_h = (row1.h - 2.0).max(14.0);
        let pill_gap = 5.0;
        let preset_widths: [f32; 4] = WorkspacePreset::ALL
            .map(|p| (p.label().chars().count() as f32 * pill_cw + 16.0).max(52.0));
        let add_label = "+ Tile";
        let add_w = (add_label.chars().count() as f32 * pill_cw + 14.0).max(50.0);
        let group_w: f32 = preset_widths.iter().sum::<f32>() + add_w + pill_gap * 4.0 + 6.0;
        let right_edge = follow_rect.x - health_reserve - 10.0;

        let title = format!(
            "CADENCE  /  {}{}",
            chrome.title,
            if chrome.dirty { "  [+]" } else { "" }
        );
        let show_presets = row1.w >= 760.0 && group_w + 260.0 < right_edge - row1.x;
        let (title_right, info_left) = if show_presets {
            let ideal_x = row1.x + (row1.w - group_w) * 0.5;
            let min_x = row1.x + 170.0;
            let max_x = (right_edge - group_w - 8.0).max(min_x);
            let mut px = ideal_x.clamp(min_x, max_x);
            let gx0 = px;
            for (preset, w) in WorkspacePreset::ALL.into_iter().zip(preset_widths) {
                let r = Rect::new(px, row1.y + 1.0, w, pill_h);
                let active = active_preset == Some(preset);
                let (bg, border, fg) = if active {
                    theme.pill_colors(theme.accent.focus, false)
                } else {
                    (
                        theme.surface.recessed,
                        theme.border.subtle,
                        theme.text.secondary,
                    )
                };
                dl.panel(
                    r,
                    bg,
                    if active {
                        theme.focus_ring(theme.accent.focus)
                    } else {
                        border
                    },
                    theme.radii.badge,
                    1.0,
                    if active { 0.14 } else { 0.0 },
                );
                dl.text(r, preset.label(), pill_font, active, fg, TextAlign::Center);
                dl.push_hit_rect(r, HitTarget::Chrome(ChromeHit::PresetPill(preset)));
                px += w + pill_gap;
            }
            px += 4.0;
            let add_r = Rect::new(px, row1.y + 1.0, add_w, pill_h);
            dl.panel(
                add_r,
                theme.surface.recessed,
                theme.border.subtle,
                theme.radii.badge,
                1.0,
                0.0,
            );
            dl.text(
                add_r,
                add_label,
                pill_font,
                false,
                theme.text.secondary,
                TextAlign::Center,
            );
            dl.push_hit_rect(add_r, HitTarget::Chrome(ChromeHit::AddTile));
            ((gx0 - 10.0).max(row1.x), add_r.right() + 10.0)
        } else {
            let split = row1.x + row1.w * 0.45;
            (split - 8.0, split)
        };

        let title_w = (title_right - row1.x).max(0.0);
        let trimmed_title = trim_to_width(&title, title_w, theme.font.title, theme);
        if !trimmed_title.is_empty() {
            dl.text(
                Rect::new(row1.x, row1.y, title_w, row1.h),
                trimmed_title,
                theme.font.title,
                true,
                theme.accent.focus,
                TextAlign::Left,
            );
        }

        let readiness = if chrome.ready {
            "ready"
        } else {
            "ASSETS MISSING"
        };
        let info = format!("{}  ·  {readiness}", chrome.audio_status);
        let info_w = (right_edge - info_left).max(0.0);
        let trimmed_info = trim_to_width(&info, info_w, theme.font.small, theme);
        if !trimmed_info.is_empty() && info_w >= 84.0 {
            dl.text(
                Rect::new(info_left, row1.y, info_w, row1.h),
                trimmed_info,
                theme.font.small,
                false,
                if chrome.ready {
                    theme.text.muted
                } else {
                    theme.accent.alert
                },
                TextAlign::Right,
            );
        }

        // Row 2: Live transport status pill + Staging/REC pills + BPM + bar.beat.step + key/scale + loop + master dBFS.
        let play_badge_w = (row2.h + 2.0).max(24.0);
        let play_rect = Rect::new(row2.x, row2.y + 2.0, play_badge_w, (row2.h - 4.0).max(12.0));
        let play_color = if chrome.playing {
            theme.accent.playhead
        } else {
            theme.text.muted
        };
        let play_fill = if chrome.playing {
            theme.tint_surface(play_color, 0.72)
        } else {
            theme.surface.recessed
        };
        dl.rounded_glow(
            play_rect,
            play_fill,
            theme.radii.badge,
            if chrome.playing {
                theme.glow.playhead * 0.5
            } else {
                0.0
            },
        );
        dl.text(
            play_rect,
            if chrome.playing { "▶" } else { "■" },
            theme.font.small,
            true,
            play_color,
            TextAlign::Center,
        );
        dl.push_hit_rect(play_rect, HitTarget::Chrome(ChromeHit::PlayToggle));

        let badge_font = theme.font.small - 1.0;
        let badge_cw = theme.char_width(badge_font);
        let status_pill: Option<(&'static str, Color, f32, f32)> = if chrome.master_clipped {
            let w = (5.0 * badge_cw + 16.0).max(50.0);
            Some(("!CLIP", theme.meter.clip, theme.glow.clip * 0.45, w))
        } else if chrome.master_hot {
            let w = (3.0 * badge_cw + 16.0).max(40.0);
            Some(("HOT", theme.meter.hot, 0.18, w))
        } else {
            None
        };
        let status_pill_reserve = status_pill.map_or(0.0, |(_, _, _, w)| w + 6.0);
        let s = theme.ui_scale().clamp(0.85, 1.50);
        // Exact fixed width for `"FINAL  L -118.2  R -118.2 dBFS"` (30 monospace glyphs) so numbers never jitter.
        let final_readout_w = (30.0 * small_cw + 4.0).ceil();
        let compact_meter_w = 64.0_f32;
        let cpu_pill_w = (8.0 * badge_cw + 22.0).max(72.0);
        let status_w = status_pill.map_or(0.0, |(_, _, _, w)| w);
        let mut row2_shed = SheddingRow::new(
            &[
                (640.0 * s, true, 8.0),
                (cpu_pill_w, chrome.show_dsp_cpu, 8.0),
                (compact_meter_w, chrome.show_compact_meter, 8.0),
                (final_readout_w, true, 8.0),
                (status_w, status_pill.is_some(), 6.0),
            ],
            play_badge_w,
        );
        row2_shed.solve(
            row2.w,
            &[
                ShedRule::Shrink {
                    slot: 0,
                    min_w: 420.0 * s,
                },
                ShedRule::Hide { slot: 2 },
                ShedRule::Shrink {
                    slot: 0,
                    min_w: 390.0 * s,
                },
                ShedRule::Hide { slot: 1 },
                ShedRule::Shrink {
                    slot: 0,
                    min_w: 0.0,
                },
            ],
        );
        let show_dsp_cpu = row2_shed.is_visible(1);
        let show_compact_meter = row2_shed.is_visible(2);
        let compact_meter_reserve = if show_compact_meter {
            compact_meter_w + 8.0
        } else {
            0.0
        };
        let cpu_pill_reserve = if show_dsp_cpu { cpu_pill_w + 8.0 } else { 0.0 };
        let right_cluster_w =
            status_pill_reserve + final_readout_w + compact_meter_reserve + cpu_pill_reserve;
        let max_meta_right =
            (row2.right() - right_cluster_w - 8.0).max(row2.x + play_badge_w + 8.0);
        let mut cursor_x = row2.x + play_badge_w + 8.0;

        if let Some(badge) = &chrome.recording_badge {
            let (accent, glow) = match chrome.recording_phase {
                CapturePhase::Recording => (theme.accent.alert, 0.36),
                CapturePhase::Armed => (theme.accent.warning_key, 0.24),
                CapturePhase::Finishing => (theme.accent.routing, 0.22),
                CapturePhase::Idle => (theme.accent.focus, 0.14),
            };
            if let Some(pill_rect) = draw_chrome_pill(
                dl,
                row2,
                &mut cursor_x,
                max_meta_right,
                small_cw,
                badge,
                accent,
                glow,
                theme,
            ) {
                dl.push_hit_rect(
                    pill_rect,
                    HitTarget::Chrome(ChromeHit::RecordBadge(DeckKind::Sample)),
                );
            }
            if chrome.input_active && cursor_x + 48.0 <= max_meta_right {
                let mw = 42.0_f32;
                let mrect = Rect::new(cursor_x, row2.y + 3.0, mw, (row2.h - 6.0).max(12.0));
                dl.panel(
                    mrect,
                    theme.surface.recessed,
                    if chrome.input_clipped {
                        theme.focus_ring(theme.accent.alert)
                    } else {
                        theme.border.hairline
                    },
                    theme.radii.badge,
                    1.0,
                    0.0,
                );
                let mi = mrect.inset(2.0, 1.5);
                StereoMeter::from_norms(chrome.input_meter)
                    .clipped(chrome.input_clipped)
                    .orientation(MeterOrientation::Horizontal)
                    .channel_gap(1.5)
                    .show_graticules(false)
                    .draw(dl, mi, theme);
                cursor_x += mw + 8.0;
            }
            if chrome.input_monitoring {
                let _ = draw_chrome_pill(
                    dl,
                    row2,
                    &mut cursor_x,
                    max_meta_right,
                    small_cw,
                    "◉ MON",
                    theme.accent.playhead,
                    0.16,
                    theme,
                );
            }
        } else if chrome.input_monitoring {
            let _ = draw_chrome_pill(
                dl,
                row2,
                &mut cursor_x,
                max_meta_right,
                small_cw,
                "◉ IN MON",
                theme.accent.playhead,
                0.16,
                theme,
            );
        }

        let mut draw_status_pill =
            |label: String, accent: Color, glow: f32, hit: Option<HitTarget>| {
                if let Some(pill_rect) = draw_chrome_pill(
                    dl,
                    row2,
                    &mut cursor_x,
                    max_meta_right,
                    small_cw,
                    &label,
                    accent,
                    glow,
                    theme,
                ) {
                    if let Some(target) = hit {
                        dl.push_hit_rect(pill_rect, target);
                    }
                }
            };
        if let Some(badge) = &chrome.audition_badge {
            draw_status_pill(
                crate::display::trim_label(badge, 32),
                theme.accent.audition,
                0.26,
                Some(HitTarget::Chrome(ChromeHit::AuditionBadge)),
            );
        }
        if chrome.take_armed {
            let rec_hit = Some(HitTarget::Chrome(ChromeHit::RecordBadge(DeckKind::Take)));
            if let Some(n) = chrome.take_recording {
                if chrome.take_capped {
                    draw_status_pill(
                        format!("● TAKE CAPPED ({n})"),
                        theme.accent.alert,
                        0.36,
                        rec_hit,
                    );
                } else if chrome.playing {
                    draw_status_pill(
                        format!("● REC TAKE ({n})"),
                        theme.accent.alert,
                        0.30,
                        rec_hit,
                    );
                } else {
                    draw_status_pill(
                        format!("● REC TAKE ({n})"),
                        theme.accent.warning_key,
                        0.22,
                        rec_hit,
                    );
                }
            } else if chrome.playing {
                draw_status_pill("● REC TAKE (0)".into(), theme.accent.alert, 0.30, rec_hit);
            } else {
                draw_status_pill("TAKE ARM".into(), theme.accent.warning_key, 0.18, rec_hit);
            }
        }
        if let Some(n) = chrome.staged_count {
            draw_status_pill(
                format!("◇ STAGED ({n})"),
                theme.accent.modulation,
                0.30,
                None,
            );
        }
        if chrome.midi_recording {
            draw_status_pill(
                "● REC · NOTE+CC".into(),
                theme.accent.alert,
                0.32,
                Some(HitTarget::Chrome(ChromeHit::RecordBadge(DeckKind::Midi))),
            );
            if let Some(target) = &chrome.midi_cc_last_recorded {
                let trimmed = crate::display::trim_label(target, 18);
                draw_status_pill(
                    format!("CC● {trimmed}"),
                    theme.accent.modulation,
                    0.20,
                    None,
                );
            }
        }
        if chrome.active_macro_count > 0 {
            let label = if chrome.active_macro_automated > 0 {
                format!(
                    "◈ MACROS {} · {} MOD",
                    chrome.active_macro_count, chrome.active_macro_automated
                )
            } else {
                format!("◈ MACROS {}", chrome.active_macro_count)
            };
            let accent = if chrome.active_macro_automated > 0 {
                theme.accent.modulation
            } else {
                theme.accent.focus
            };
            draw_status_pill(
                label,
                accent,
                0.18,
                Some(HitTarget::Chrome(ChromeHit::MacroBadge)),
            );
        }

        if chrome.live_values > 0 {
            let label = if chrome.live_values == 1 {
                "◆ 1 LIVE VALUE".to_string()
            } else {
                format!("◆ {} LIVE VALUES", chrome.live_values)
            };
            draw_status_pill(label, theme.accent.warning_key, 0.24, None);
        }

        if chrome.live_timing_cycle || chrome.live_edits_on_launch {
            let q_label = if chrome.live_edits_on_launch {
                format!("Q: {} · EDITS", chrome.live_timing_label)
            } else {
                format!("Q: {}", chrome.live_timing_label)
            };
            let accent = if chrome.live_timing_cycle {
                theme.accent.modulation
            } else {
                theme.accent.routing
            };
            draw_status_pill(crate::display::trim_label(&q_label, 24), accent, 0.20, None);
        }

        let mut meta = vec![
            chrome.source_label.to_string(),
            format!("{:.1} BPM", chrome.bpm),
            chrome.time_signature.clone(),
            format!("{:03}.{}.{}", chrome.bar, chrome.beat, chrome.substep),
            format!("{} {}", chrome.root_note, chrome.scale_name),
        ];
        if let Some(context) = &chrome.song_context {
            meta.push(crate::display::trim_label(context, 34));
        }
        meta.push(chrome.loop_label.clone());
        if !(chrome.live_timing_cycle || chrome.live_edits_on_launch) {
            meta.push(format!("Q: {}", chrome.live_timing_label));
        }
        if chrome.override_count > 0 {
            meta.push(format!(
                "{} override{}",
                chrome.override_count,
                if chrome.override_count == 1 { "" } else { "s" }
            ));
        }
        if chrome.pending_count > 0 {
            meta.push(format!("{} pending", chrome.pending_count));
        }
        if let Some(end) = chrome.end_rule_label {
            meta.push(format!("end: {end}"));
        }
        if chrome.from_here {
            meta.push("' FROM HERE".into());
        }
        if chrome.jam_active {
            meta.push("JAM".into());
        }
        if chrome.midi_learning {
            meta.push("◉ MIDI LEARN".into());
        }
        if let Some(port) = &chrome.midi_port {
            let fb = if chrome.midi_out_port.is_some() {
                "↔"
            } else {
                ""
            };
            let last = chrome
                .midi_last
                .as_ref()
                .map_or_else(String::new, |m| format!(" {m}"));
            meta.push(format!("MIDI{fb} {port}{last}"));
        } else if let Some(out_port) = &chrome.midi_out_port {
            meta.push(format!("MIDI→ {out_port}"));
        }

        let meta_w = (max_meta_right - cursor_x).max(0.0);
        let meta_text = trim_to_width(&meta.join("  ·  "), meta_w, theme.font.body, theme);
        if !meta_text.is_empty() {
            dl.text(
                Rect::new(cursor_x, row2.y, meta_w, row2.h),
                meta_text,
                theme.font.body,
                false,
                theme.text.primary,
                TextAlign::Left,
            );
        }

        let mut right_x = row2.right();
        if let Some((label, accent, glow, w)) = status_pill {
            let prect = Rect::new(right_x - w, row2.y + 2.0, w, (row2.h - 4.0).max(12.0));
            let (bg, _, fg) = theme.pill_colors(accent, false);
            dl.panel(
                prect,
                bg,
                theme.focus_ring(accent),
                theme.radii.badge,
                1.0,
                glow,
            );
            dl.text(prect, label, badge_font, true, fg, TextAlign::Center);
            dl.push_hit_rect(prect, HitTarget::Chrome(ChromeHit::ClipClear));
            right_x = prect.x - 6.0;
        }

        let meter_str = format!(
            "FINAL  L {}  R {} dBFS",
            chrome.master_peak_left_db, chrome.master_peak_right_db,
        );
        let meter_col = if chrome.master_clipped {
            theme.meter.clip
        } else if chrome.master_hot {
            theme.meter.hot
        } else {
            theme.accent.routing
        };
        let final_rect = Rect::new(right_x - final_readout_w, row2.y, final_readout_w, row2.h);
        dl.text(
            final_rect,
            meter_str,
            theme.font.small,
            chrome.master_clipped,
            meter_col,
            TextAlign::Right,
        );
        dl.push_hit_rect(final_rect, HitTarget::Chrome(ChromeHit::ClipClear));
        right_x = final_rect.x;

        // Optional compact stereo bar meter pill beside FINAL (Auto when Output Scope hidden / Always / Off).
        if show_compact_meter {
            let mrect = Rect::new(
                right_x - 8.0 - compact_meter_w,
                row2.y + 2.0,
                compact_meter_w,
                (row2.h - 4.0).max(12.0),
            );
            let border = if chrome.master_clipped {
                theme.focus_ring(theme.meter.clip)
            } else if chrome.master_hot {
                theme.focus_ring(theme.meter.hot)
            } else {
                theme.border.hairline
            };
            dl.panel(
                mrect,
                theme.surface.recessed,
                border,
                theme.radii.badge,
                1.0,
                if chrome.master_clipped {
                    theme.glow.clip * 0.25
                } else {
                    0.0
                },
            );
            let mi = mrect.inset(2.0, 1.5);
            StereoMeter::from_norms(chrome.master_meter)
                .hot(chrome.master_hot)
                .clipped(chrome.master_clipped)
                .is_master(true)
                .observed(chrome.output_observed)
                .orientation(MeterOrientation::Horizontal)
                .channel_gap(1.5)
                .show_graticules(false)
                .draw(dl, mi, theme);
            dl.push_hit_rect(mrect, HitTarget::Chrome(ChromeHit::ClipClear));
            right_x = mrect.x;
        }

        // Fixed-width top-bar DSP CPU pill (e.g. `"DSP  14%"`, `"DSP 100%"`) + mini bottom bar & peak tick.
        if show_dsp_cpu {
            let crect = Rect::new(
                right_x - 8.0 - cpu_pill_w,
                row2.y + 2.0,
                cpu_pill_w,
                (row2.h - 4.0).max(12.0),
            );
            let health = chrome.audio_health;
            let has_cpu = chrome.output_observed || health.cpu_load > 0.0 || health.overloaded;
            let cpu_pct = (health.cpu_load.max(0.0) * 100.0).round().min(999.0);
            let cpu_col = if has_cpu {
                dsp_cpu_color(health.cpu_load, health.overloaded, theme)
            } else {
                theme.text.muted
            };
            let cpu_label = if has_cpu {
                format!("DSP {:3.0}%", cpu_pct)
            } else {
                "DSP  --%".into()
            };
            let warn = health.overloaded || health.cpu_load >= 0.70;
            let (bg, border, text_col) = if warn {
                let (pbg, _, pfg) = theme.pill_colors(cpu_col, false);
                (pbg, theme.focus_ring(cpu_col), pfg)
            } else {
                (theme.surface.recessed, theme.border.hairline, cpu_col)
            };
            dl.panel(
                crect,
                bg,
                border,
                theme.radii.badge,
                1.0,
                if health.overloaded || health.cpu_load >= 0.85 {
                    0.22
                } else {
                    0.0
                },
            );
            dl.text(
                Rect::new(crect.x + 2.0, crect.y, crect.w - 4.0, crect.h - 3.0),
                cpu_label,
                badge_font,
                warn,
                text_col,
                TextAlign::Center,
            );
            // Subtle 2px load bar + peak hold tick along the bottom inside edge of the pill.
            let bar = Rect::new(crect.x + 4.0, crect.bottom() - 3.5, crect.w - 8.0, 2.0);
            dl.fill(bar, theme.meter.track_bg);
            if has_cpu {
                let fw = bar.w * health.cpu_load.clamp(0.0, 1.0);
                if fw > 0.5 {
                    dl.fill(Rect::new(bar.x, bar.y, fw, bar.h), cpu_col);
                }
                if health.peak_cpu_load > 0.01 {
                    let px = (bar.x + bar.w * health.peak_cpu_load.clamp(0.0, 1.0) - 0.75)
                        .clamp(bar.x, bar.right() - 1.5);
                    dl.fill(Rect::new(px, bar.y, 1.5, bar.h), theme.meter.hold_tick);
                }
            }
        }
    });
}

const TRAIL_INDENT: &str = "  ";
const TRAIL_SEP: &str = "  ›  ";
const TRAIL_ELLIPSIS_PREFIX: &str = "  …  ›  ";

/// Fit a breadcrumb trail on one line and return `(text, Vec<(crumb_idx, char_start, char_len)>)`.
fn fit_trail_layout(trail: &[String], max_chars: usize) -> (String, Vec<(usize, usize, usize)>) {
    if trail.is_empty() || max_chars == 0 {
        return (String::new(), Vec::new());
    }
    let sep_chars = TRAIL_SEP.chars().count();
    let collect_spans = |prefix_chars: usize, start: usize| -> Vec<(usize, usize, usize)> {
        let mut col = prefix_chars;
        let mut spans = Vec::with_capacity(trail.len() - start);
        for (idx, item) in trail.iter().enumerate().skip(start) {
            let len = item.chars().count();
            spans.push((idx, col, len));
            col += len + sep_chars;
        }
        spans
    };

    let full = format!("{TRAIL_INDENT}{}", trail.join(TRAIL_SEP));
    if full.chars().count() <= max_chars {
        let spans = collect_spans(TRAIL_INDENT.chars().count(), 0);
        return (full, spans);
    }
    let prefix_chars = TRAIL_ELLIPSIS_PREFIX.chars().count();
    for start in 1..trail.len() {
        let candidate = format!("{TRAIL_ELLIPSIS_PREFIX}{}", trail[start..].join(TRAIL_SEP));
        if candidate.chars().count() <= max_chars {
            let spans = collect_spans(prefix_chars, start);
            return (candidate, spans);
        }
    }
    let last_idx = trail.len() - 1;
    let current = &trail[last_idx];
    if trail.len() > 1 && max_chars >= prefix_chars + 4 {
        let trimmed = crate::display::trim_label(current, max_chars - prefix_chars);
        let len = trimmed.chars().count();
        (
            format!("{TRAIL_ELLIPSIS_PREFIX}{trimmed}"),
            vec![(last_idx, prefix_chars, len)],
        )
    } else if max_chars > TRAIL_INDENT.len() + 1 {
        let trimmed = crate::display::trim_label(current, max_chars - TRAIL_INDENT.len());
        let len = trimmed.chars().count();
        (
            format!("{TRAIL_INDENT}{trimmed}"),
            vec![(last_idx, TRAIL_INDENT.chars().count(), len)],
        )
    } else {
        let trimmed = crate::display::trim_label(current, max_chars);
        let len = trimmed.chars().count();
        (trimmed, vec![(last_idx, 0, len)])
    }
}

pub fn draw_trail(dl: &mut DisplayList, area: Rect, trail: &[String], theme: &Theme) {
    if trail.is_empty() || area.is_empty() {
        return;
    }
    dl.with_clip(area, |dl| {
        dl.rounded(area, theme.surface.recessed, theme.radii.badge);
        let text_rect = area.inset(6.0, 0.0);
        let cw = theme.char_width(theme.font.small).max(1.0);
        let max_chars = (text_rect.w / cw).floor().max(0.0) as usize;
        let (text, spans) = fit_trail_layout(trail, max_chars);
        if !text.is_empty() {
            dl.text(
                text_rect,
                text,
                theme.font.small,
                false,
                theme.text.secondary,
                TextAlign::Left,
            );
            for (crumb_idx, char_start, char_len) in spans {
                if char_len == 0 {
                    continue;
                }
                let x = text_rect.x + char_start as f32 * cw;
                let w = (char_len as f32 * cw).min((text_rect.right() - x).max(0.0));
                if w > 0.5 {
                    dl.push_hit_rect(
                        Rect::new(x, area.y, w, area.h),
                        HitTarget::Chrome(ChromeHit::TrailCrumb(crumb_idx)),
                    );
                }
            }
        }
    });
}

pub fn draw_footer(dl: &mut DisplayList, area: Rect, chrome: &ChromeView, theme: &Theme) {
    if area.is_empty() {
        return;
    }
    dl.with_clip(area, |dl| {
        dl.quad_full(
            area,
            QuadStyle::gradient(theme.surface.header, theme.surface.recessed),
        );
        dl.fill(
            Rect::new(area.x, area.y, area.w, 1.0),
            theme.border.hairline,
        );

        let inner = area.inset(10.0, 4.0);
        let top_h = (inner.h * (26.0 / 48.0)).round().clamp(20.0, inner.h);
        let (top_row, bot_row) = inner.split_top(top_h);

        // Mode pill on left of top row.
        let mode_text = match chrome.pending_key_count {
            Some(n) => format!("{} · {n}", chrome.mode_name),
            None => chrome.mode_name.to_string(),
        };
        let mode_w = (mode_text.chars().count() as f32 * theme.char_width(theme.font.small) + 20.0)
            .clamp(78.0, 220.0);
        let mode_rect = Rect::new(
            top_row.x,
            top_row.y + 2.0,
            mode_w,
            (top_row.h - 4.0).max(14.0),
        );
        let (mode_accent, mode_border_w, mode_glow) = match chrome.mode_badge_tone {
            ChromeModeBadgeTone::Jam => (theme.accent.jam, 1.5, theme.glow.jam_border * 0.75),
            ChromeModeBadgeTone::Edit => (theme.accent.edit, 1.5, theme.glow.edit_border * 0.75),
            ChromeModeBadgeTone::StepInsert => (theme.accent.playhead, 1.4, 0.26),
            ChromeModeBadgeTone::ValueEntry => {
                (theme.accent.edit, 1.4, theme.glow.edit_border * 0.65)
            }
            ChromeModeBadgeTone::Stage => (theme.accent.jam, 1.2, 0.22),
            ChromeModeBadgeTone::CommandModal => (theme.accent.warning_key, 1.2, 0.18),
            ChromeModeBadgeTone::Focus => (theme.accent.focus, 1.0, 0.16),
        };
        let (mode_bg, _, mode_fg) = theme.pill_colors(mode_accent, false);
        dl.panel(
            mode_rect,
            mode_bg,
            theme.focus_ring(mode_accent),
            theme.radii.badge,
            mode_border_w,
            mode_glow,
        );
        dl.text(
            mode_rect,
            mode_text,
            theme.font.small,
            true,
            mode_fg,
            TextAlign::Center,
        );
        dl.push_hit_rect(mode_rect, HitTarget::Chrome(ChromeHit::ModeToggle));

        let right_rect = Rect::new(
            mode_rect.right() + 10.0,
            top_row.y,
            (top_row.w - mode_w - 10.0).max(0.0),
            top_row.h,
        );

        if let Some(search) = &chrome.search_line {
            dl.panel(
                right_rect.inset(0.0, 1.0),
                theme.surface.recessed,
                theme.focus_ring(theme.accent.focus),
                theme.radii.badge,
                1.0,
                0.14,
            );
            let search_rect = right_rect.inset(8.0, 0.0);
            let search_text = trim_to_width(
                &format!("/{search}▏"),
                search_rect.w,
                theme.font.body,
                theme,
            );
            if !search_text.is_empty() {
                dl.text(
                    search_rect,
                    search_text,
                    theme.font.body,
                    true,
                    theme.accent.focus,
                    TextAlign::Left,
                );
            }
        } else {
            // Contextual keyboard hints strip.
            let mut x = right_rect.x;
            let cw = theme.char_width(theme.font.small);
            for (key, desc) in &chrome.hints {
                let kw = key.chars().count() as f32 * cw + 10.0;
                let dw = desc.chars().count() as f32 * cw + 14.0;
                if x + kw + dw > right_rect.right() {
                    break;
                }
                let krect = Rect::new(x, right_rect.y + 3.0, kw, (right_rect.h - 6.0).max(12.0));
                dl.panel(
                    krect,
                    theme.surface.elevated,
                    theme.border.subtle,
                    theme.radii.badge,
                    1.0,
                    0.0,
                );
                dl.text(
                    krect,
                    key.as_str(),
                    theme.font.small,
                    true,
                    theme.accent.warning_key,
                    TextAlign::Center,
                );
                dl.text(
                    Rect::new(
                        krect.right() + 5.0,
                        right_rect.y,
                        (dw - 5.0).max(0.0),
                        right_rect.h,
                    ),
                    desc.as_str(),
                    theme.font.small,
                    false,
                    theme.text.secondary,
                    TextAlign::Left,
                );
                x += kw + dw + 4.0;
            }
        }

        // Bottom row: chain breadcrumb on left, status message on right.
        let small_cw = theme.char_width(theme.font.small).max(1.0);
        let gap = 12.0;
        let (chain_rect, status_rect) = if chrome.status.is_empty() {
            (bot_row, Rect::default())
        } else if chrome.chain.is_empty() {
            (Rect::default(), bot_row)
        } else {
            let avail = (bot_row.w - gap).max(0.0);
            let chain_need = (chrome.chain.chars().count() as f32 * small_cw + 2.0).ceil();
            let status_need = (chrome.status.chars().count() as f32 * small_cw + 2.0).ceil();
            let chain_w = if status_need < avail * 0.56 {
                (avail - status_need).clamp(0.0, avail)
            } else if chain_need < avail * 0.44 {
                chain_need.clamp(0.0, avail)
            } else {
                avail * 0.44
            };
            let status_w = (avail - chain_w).max(0.0);
            (
                Rect::new(bot_row.x, bot_row.y, chain_w, bot_row.h),
                Rect::new(bot_row.x + chain_w + gap, bot_row.y, status_w, bot_row.h),
            )
        };
        let chain_text =
            trim_to_width(chrome.chain.as_str(), chain_rect.w, theme.font.small, theme);
        if !chain_text.is_empty() {
            dl.text(
                chain_rect,
                chain_text,
                theme.font.small,
                false,
                theme.text.muted,
                TextAlign::Left,
            );
        }
        let status_text = trim_to_width(
            chrome.status.as_str(),
            status_rect.w,
            theme.font.small,
            theme,
        );
        if !status_text.is_empty() {
            dl.text(
                status_rect,
                status_text,
                theme.font.small,
                chrome.status_alert,
                if chrome.status_alert {
                    theme.accent.alert
                } else {
                    theme.text.secondary
                },
                TextAlign::Right,
            );
        }
    });
}

/// Total horizontal logical pixel inset added by `draw_deck_frame` (`1.5*2 + 6.0*2`).
pub const DECK_FRAME_INSET_X: f32 = 15.0;

/// Configuration for [`draw_deck_frame`].
#[derive(Clone, Copy, Debug)]
pub struct DeckFrameSpec<'a> {
    pub title: &'a str,
    pub right_badge: Option<&'a str>,
    pub accent: Color,
    pub focused: bool,
    pub mode: UiModeKind,
}

/// Baseline height of a deck frame header strip at `ui_scale = 1.0`.
const BASE_DECK_FRAME_HEADER_H: f32 = 24.0;
/// Inner border inset of a deck frame in logical pixels.
const DECK_FRAME_BORDER_INSET: f32 = 1.5;

/// Scaled height of a deck frame header strip for `ui_scale` (`0.85..=1.50`).
#[inline]
pub fn deck_frame_header_height(ui_scale: f32) -> f32 {
    let s = crate::metrics::sanitize_ui_scale(ui_scale);
    (BASE_DECK_FRAME_HEADER_H * s).round().max(22.0)
}

/// Scaled total vertical inset added by `draw_deck_frame` for `ui_scale`.
#[inline]
pub fn deck_frame_inset_y_scaled(ui_scale: f32) -> f32 {
    DECK_FRAME_BORDER_INSET * 2.0 + deck_frame_header_height(ui_scale) + 10.0
}

/// Scaled height of a shared deck mode tab bar (`Rack`, `Devices`) for `theme`.
#[inline]
pub fn deck_tab_bar_height(theme: &Theme) -> f32 {
    theme.scale_px(26.0).max(24.0)
}

/// Compute the logical header strip rect for a deck outer `area` at `ui_scale`.
pub fn deck_frame_header_rect_scaled(area: Rect, ui_scale: f32) -> Rect {
    area.inset(DECK_FRAME_BORDER_INSET, DECK_FRAME_BORDER_INSET)
        .split_top(deck_frame_header_height(ui_scale))
        .0
}

/// Draw a deck's outer panel + header strip, returning the inner content `Rect`.
///
/// Mode signaling is applied centrally here so every deck shares identical visual grammar:
/// - `NORMAL`: `accent` (cyan), `1.5px` border, subtle `focus_border` glow.
/// - `EDIT`: `theme.accent.edit` (amber), `2.0px` glowing border (`edit_border`).
/// - `JAM`: `theme.accent.jam` (electric violet/magenta), `2.2px` glowing border (`jam_border`).
pub fn draw_deck_frame(
    dl: &mut DisplayList,
    area: Rect,
    spec: &DeckFrameSpec<'_>,
    theme: &Theme,
) -> Rect {
    draw_deck_frame_with_badge_hit(dl, area, spec, None, theme)
}

/// Draw a deck's outer panel + header strip and optionally emit a hit target on the right badge.
pub fn draw_deck_frame_with_badge_hit(
    dl: &mut DisplayList,
    area: Rect,
    spec: &DeckFrameSpec<'_>,
    right_badge_hit: Option<HitTarget>,
    theme: &Theme,
) -> Rect {
    let DeckFrameSpec {
        title,
        right_badge,
        accent,
        focused,
        mode,
    } = *spec;
    let is_jam = focused && mode == UiModeKind::Jam;
    let is_compose = focused && mode == UiModeKind::Compose;
    let header_accent = if is_jam {
        theme.accent.jam
    } else if is_compose {
        theme.accent.edit
    } else {
        accent
    };
    let border_col = if is_jam || is_compose {
        theme.subtle_border(header_accent)
    } else if focused {
        theme.subtle_border(accent)
    } else {
        theme.border.hairline
    };
    let _ = crate::widgets::CardShell {
        radius: theme.radii.panel,
        opacity: 0.98,
        pad_x: 0.0,
        pad_y: 0.0,
        shadow_offset_y: 2.0,
        shadow_expand: 0.5,
        shadow_alpha: if focused { 0.22 } else { 0.14 },
        border_override: Some(border_col),
        sheen_inset_x: 10.0,
    }
    .draw(dl, area, theme);

    let inner_radius = (theme.radii.panel - DECK_FRAME_BORDER_INSET).max(1.0);
    let header_h = deck_frame_header_height(theme.ui_scale());
    let (hdr, body) = area
        .inset(DECK_FRAME_BORDER_INSET, DECK_FRAME_BORDER_INSET)
        .split_top(header_h);
    let (hdr_top, hdr_bot) = if focused {
        let top_emph = if is_jam || is_compose { 0.36 } else { 0.22 };
        let bot_emph = if is_jam || is_compose { 0.16 } else { 0.08 };
        (
            theme.tint_surface(header_accent, top_emph),
            theme.tint_surface(header_accent, bot_emph),
        )
    } else {
        (theme.surface.header, theme.surface.elevated)
    };
    let divider_col = if focused {
        theme.subtle_border(header_accent)
    } else {
        theme.border.hairline
    };

    dl.with_clip(hdr, |dl| {
        // Extend downward by `inner_radius` inside the header clip so top corners conform
        // seamlessly to the rounded outer panel interior while the bottom edge stays flat.
        let hdr_fill = Rect::new(hdr.x, hdr.y, hdr.w, hdr.h + inner_radius);
        dl.quad_full(
            hdr_fill,
            QuadStyle::gradient(hdr_top, hdr_bot).with_radius(inner_radius),
        );
        draw_glass_top_sheen(dl, hdr, inner_radius + 1.0, theme.glass.highlight);
        if focused {
            let bar_h = (hdr.h - 8.0).max(8.0);
            dl.rounded(
                Rect::new(hdr.x + 3.0, hdr.y + (hdr.h - bar_h) * 0.5, 2.5, bar_h),
                header_accent,
                1.25,
            );
        }
        dl.fill(
            Rect::new(hdr.x, hdr.bottom() - 1.0, hdr.w, 1.0),
            divider_col,
        );

        let title_x = hdr.x + if focused { 9.5 } else { 8.0 };
        let controls_reserve = tile_header_controls_reserve(hdr.w, theme.ui_scale());
        let content_right = (hdr.right() - controls_reserve).max(title_x);

        let small_cw = theme.char_width(theme.font.small).max(1.0);
        let title_min_w =
            (title.chars().count() as f32 * small_cw + 8.0).min((content_right - title_x) * 0.52);
        let max_badge_w = (content_right - title_x - title_min_w - 14.0).max(0.0);
        let badge_w = right_badge.map_or(0.0, |b| {
            (b.chars().count() as f32 * small_cw + 16.0).min(max_badge_w)
        });
        let title_w = if right_badge.is_some() && badge_w >= 24.0 {
            (content_right - badge_w - title_x - 14.0).max(0.0)
        } else {
            (content_right - title_x - 8.0).max(0.0)
        };
        let title_max_chars = (title_w / small_cw).floor() as usize;
        let trimmed_title = crate::display::trim_label(title, title_max_chars);
        if !trimmed_title.is_empty() {
            dl.text(
                Rect::new(title_x, hdr.y, title_w, hdr.h),
                trimmed_title,
                theme.font.small,
                true,
                if focused {
                    header_accent
                } else {
                    theme.text.secondary
                },
                TextAlign::Left,
            );
        }
        if let Some(badge) = right_badge {
            if badge_w >= 24.0 {
                let badge_max_chars = ((badge_w - 4.0).max(0.0) / small_cw).floor() as usize;
                let trimmed_badge = crate::display::trim_label(badge, badge_max_chars);
                if !trimmed_badge.is_empty() {
                    let badge_rect =
                        Rect::new(content_right - badge_w - 6.0, hdr.y, badge_w, hdr.h);
                    dl.text(
                        badge_rect,
                        trimmed_badge,
                        theme.font.small,
                        false,
                        theme.text.muted,
                        TextAlign::Right,
                    );
                    if let Some(hit) = right_badge_hit {
                        dl.push_hit_rect(badge_rect, hit);
                    }
                }
            }
        }
    });

    body.inset(6.0, 5.0)
}

/// Width reserved on the right edge of every tile header for the unified `[▾] [Follow/Pin] [+] [×]` pills.
#[inline]
pub fn tile_header_controls_reserve(header_w: f32, ui_scale: f32) -> f32 {
    let s = crate::metrics::sanitize_ui_scale(ui_scale);
    if header_w < 190.0 * s {
        0.0
    } else if header_w < 280.0 * s {
        (68.0 * s).round()
    } else {
        (126.0 * s).round()
    }
}

/// Draw the unified BSP tile action pills (`[▾]` Lens switch, `[Pin]`/`[Follow]`, `[+]` Split, `[×]` Close)
/// inside a tile's header strip on `Base` above the tile drag strip.
pub fn draw_tile_header_controls(
    dl: &mut DisplayList,
    tile_rect: Rect,
    tile_id: TileId,
    pinned: bool,
    can_close: bool,
    theme: &Theme,
) {
    let hdr = deck_frame_header_rect_scaled(tile_rect, theme.ui_scale());
    let s = crate::metrics::sanitize_ui_scale(theme.ui_scale());
    if hdr.w < 190.0 * s || hdr.h < 14.0 {
        return;
    }
    let btn_h = (hdr.h - 6.0).max(13.0);
    let btn_y = hdr.y + (hdr.h - btn_h) * 0.5;
    let gap = 4.0;
    let font = (theme.font.small - 1.0).max(8.5);
    let sq_w = (18.0 * s).round().max(16.0);
    let compact = hdr.w < 280.0 * s;

    let mut rx = hdr.right() - 5.0;

    dl.with_clip(hdr, |dl| {
        // [×] Close tile (only when more than 1 tile exists)
        if can_close {
            rx -= sq_w;
            let r = Rect::new(rx, btn_y, sq_w, btn_h);
            dl.panel(
                r,
                theme.surface.recessed,
                theme.border.subtle,
                theme.radii.badge,
                1.0,
                0.0,
            );
            dl.text(r, "×", font, true, theme.text.muted, TextAlign::Center);
            dl.push_hit_rect(r, HitTarget::Chrome(ChromeHit::TileCloseButton(tile_id)));
            rx -= gap;
        }

        // [+] Split tile
        rx -= sq_w;
        let split_r = Rect::new(rx, btn_y, sq_w, btn_h);
        dl.panel(
            split_r,
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.badge,
            1.0,
            0.0,
        );
        dl.text(
            split_r,
            "+",
            font,
            true,
            theme.text.secondary,
            TextAlign::Center,
        );
        dl.push_hit_rect(
            split_r,
            HitTarget::Chrome(ChromeHit::TileSplitButton(tile_id)),
        );
        rx -= gap;

        if !compact {
            // [Pin] / [Follow] pill
            let pin_label = if pinned { "Pin" } else { "Follow" };
            let pin_w = (48.0 * s).round().max(42.0);
            rx -= pin_w;
            let pin_r = Rect::new(rx, btn_y, pin_w, btn_h);
            let (bg, border, fg) = if pinned {
                theme.pill_colors(theme.accent.edit, false)
            } else {
                (
                    theme.surface.recessed,
                    theme.border.subtle,
                    theme.text.muted,
                )
            };
            dl.panel(
                pin_r,
                bg,
                if pinned {
                    theme.focus_ring(theme.accent.edit)
                } else {
                    border
                },
                theme.radii.badge,
                1.0,
                if pinned { 0.12 } else { 0.0 },
            );
            dl.text(pin_r, pin_label, font, pinned, fg, TextAlign::Center);
            dl.push_hit_rect(pin_r, HitTarget::Chrome(ChromeHit::TilePinButton(tile_id)));
            rx -= gap;

            // [▾] Cycle Lens kind
            rx -= sq_w;
            let lens_r = Rect::new(rx, btn_y, sq_w, btn_h);
            dl.panel(
                lens_r,
                theme.surface.recessed,
                theme.border.subtle,
                theme.radii.badge,
                1.0,
                0.0,
            );
            dl.text(
                lens_r,
                "▾",
                font,
                true,
                theme.accent.focus,
                TextAlign::Center,
            );
            dl.push_hit_rect(
                lens_r,
                HitTarget::Chrome(ChromeHit::TileLensButton(tile_id)),
            );
        }
    });
}

/// Draw a subtle interactive split gutter grip between two adjacent BSP tiles.
pub fn draw_split_gutter(
    dl: &mut DisplayList,
    visual_rect: Rect,
    hit_rect: Rect,
    split_id: cadence_app::layout::SplitId,
    axis: SplitAxis,
    theme: &Theme,
) {
    // Subtle center handle bar inside the gutter gap.
    let grip = match axis {
        SplitAxis::Horizontal => {
            let gh = (visual_rect.h * 0.16).clamp(18.0, 44.0);
            Rect::new(
                visual_rect.x + (visual_rect.w - 2.0) * 0.5,
                visual_rect.y + (visual_rect.h - gh) * 0.5,
                2.0,
                gh,
            )
        }
        SplitAxis::Vertical => {
            let gw = (visual_rect.w * 0.12).clamp(24.0, 56.0);
            Rect::new(
                visual_rect.x + (visual_rect.w - gw) * 0.5,
                visual_rect.y + (visual_rect.h - 2.0) * 0.5,
                gw,
                2.0,
            )
        }
    };
    dl.rounded(grip, theme.border.subtle, 1.0);
    dl.push_hit_rect(
        hit_rect,
        HitTarget::Chrome(ChromeHit::SplitGutter { split_id, axis }),
    );
}

/// Draw the translucent cyan auto-snap drop preview overlay while dragging a tile header.
pub fn draw_tile_snap_overlay(
    dl: &mut DisplayList,
    preview_rect: Rect,
    zone: DropZone,
    theme: &Theme,
) {
    if preview_rect.is_empty() {
        return;
    }
    let accent = theme.accent.focus;
    let fill = theme.translucent_tint(accent, 0.18);
    let border = theme.glow_tint(accent, 0.88);
    dl.panel(preview_rect, fill, border, theme.radii.panel, 2.0, 0.28);

    let label = zone.label();
    let badge_w = (label.chars().count() as f32 * theme.char_width(theme.font.small) + 22.0)
        .min((preview_rect.w - 16.0).max(0.0));
    let badge_h = 24.0_f32.min((preview_rect.h - 12.0).max(0.0));
    if badge_w >= 48.0 && badge_h >= 16.0 {
        let badge = Rect::new(
            preview_rect.x + (preview_rect.w - badge_w) * 0.5,
            preview_rect.y + (preview_rect.h - badge_h) * 0.5,
            badge_w,
            badge_h,
        );
        dl.panel(
            badge,
            theme.translucent_tint(theme.surface.header, 0.94),
            border,
            theme.radii.badge,
            1.2,
            0.16,
        );
        dl.text(
            badge,
            label,
            theme.font.small,
            true,
            accent,
            TextAlign::Center,
        );
    }
}

/// Semantic specification for a shared top deck mode tab bar (`Rack`, `Devices`).
pub struct DeckTabBarSpec<'a> {
    pub tabs: &'a [(&'static str, bool)],
    /// Optional per-tab hit targets aligned 1:1 with `tabs`.
    pub tab_hits: &'a [HitTarget],
    pub active_accent: Color,
    /// Optional trailing context badge rendered immediately after the tab pills (e.g. Rack zone badge).
    pub badge: Option<(&'a str, Color)>,
    /// Optional right-aligned contextual shortcut hint rendered when horizontal space allows.
    pub right_hint: Option<&'a str>,
}

/// Shared deck mode tab bar painter used by tabbed decks (`Instrument Rack`, `Devices`).
pub fn draw_deck_tab_bar(
    dl: &mut DisplayList,
    bar: Rect,
    spec: &DeckTabBarSpec<'_>,
    theme: &Theme,
) {
    if bar.is_empty() {
        return;
    }
    dl.with_clip(bar, |dl| {
        let font = theme.font.small;
        let cw = theme.char_width(font);
        let min_pill_h = theme.scale_px(18.0).max(16.0);
        let max_pill_h = theme.scale_px(22.0).max(20.0);
        let pill_h = (bar.h - 5.0).clamp(min_pill_h.min(bar.h), max_pill_h.max(min_pill_h));
        let pill_y = bar.y + ((bar.h - pill_h - 1.0) * 0.5).max(0.0);
        let tab_pad_x = theme.scale_px(18.0).max(14.0);

        let mut tx = bar.x;
        for (idx, &(label, active)) in spec.tabs.iter().enumerate() {
            let tw = label.chars().count() as f32 * cw + tab_pad_x;
            let tr = Rect::new(tx, pill_y, tw, pill_h);
            let (fill, border, fg) = if active {
                let (bg, bdr, _) = theme.pill_colors(spec.active_accent, true);
                (bg, bdr, spec.active_accent)
            } else {
                (
                    theme.surface.recessed,
                    theme.border.subtle,
                    theme.text.secondary,
                )
            };
            dl.panel(
                tr,
                fill,
                border,
                theme.radii.badge,
                if active { 1.2 } else { 1.0 },
                if active { 0.16 } else { 0.0 },
            );
            dl.text(tr, label, font, active, fg, TextAlign::Center);
            if let Some(&hit) = spec.tab_hits.get(idx) {
                dl.push_hit_rect(tr, hit);
            }
            tx += tw + 5.0;
        }

        if let Some((badge_text, badge_accent)) = spec.badge {
            if !badge_text.is_empty() {
                let zfont = theme.font.small - 1.0;
                let zcw = theme.char_width(zfont);
                let avail = (bar.right() - tx - 8.0).max(0.0);
                let zw = (badge_text.chars().count() as f32 * zcw + 16.0).min(avail.min(220.0));
                if zw >= 56.0 {
                    tx += 4.0;
                    let zr = Rect::new(tx, pill_y, zw, pill_h);
                    let (zbg, zborder, zfg) = theme.pill_colors(badge_accent, false);
                    dl.panel(zr, zbg, zborder, theme.radii.badge, 1.0, 0.0);
                    let max_c = ((zr.w - 10.0) / zcw).floor().max(4.0) as usize;
                    dl.text(
                        zr.inset(5.0, 0.0),
                        crate::display::trim_label(badge_text, max_c),
                        zfont,
                        true,
                        zfg,
                        TextAlign::Center,
                    );
                    tx += zw + 6.0;
                }
            }
        }

        if let Some(hint) = spec.right_hint {
            let rem_w = (bar.right() - tx - 8.0).max(0.0);
            let hint_w = (rem_w - 6.0).max(0.0);
            if hint_w >= 104.0 {
                let hfont = theme.font.small - 1.0;
                let trimmed = trim_to_width(hint, hint_w, hfont, theme);
                if !trimmed.is_empty() {
                    dl.text(
                        Rect::new(tx + 6.0, pill_y, hint_w, pill_h),
                        trimmed,
                        hfont,
                        false,
                        theme.text.muted,
                        TextAlign::Right,
                    );
                }
            }
        }

        dl.fill(
            Rect::new(bar.x, bar.bottom() - 2.0, bar.w, 1.0),
            theme.dimmed(theme.border.subtle, 0.7),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deck_frame_trims_long_right_badge_to_prevent_title_overlap() {
        let theme = Theme::cadence_dark();
        let small_cw = theme.char_width(theme.font.small);
        let long_badge =
            "Notes · SHARED DEFINITION · 320 steps · zoom 100% · ▶ PLAY step 84 · 2 uses · local exception";

        // Narrow pane: badge must be trimmed with an ellipsis and stay strictly to the right of title.
        let mut narrow_dl = DisplayList::new(420.0, 300.0, 1.0);
        draw_deck_frame(
            &mut narrow_dl,
            Rect::new(0.0, 0.0, 420.0, 240.0),
            &DeckFrameSpec {
                title: "Moving lead",
                right_badge: Some(long_badge),
                accent: theme.accent.focus,
                focused: true,
                mode: UiModeKind::Normal,
            },
            &theme,
        );
        assert_eq!(narrow_dl.base.texts.len(), 2);
        let title_run = &narrow_dl.base.texts[0];
        let badge_run = &narrow_dl.base.texts[1];
        assert_eq!(title_run.text, "Moving lead");
        assert!(badge_run.text.ends_with('…'));
        assert!(badge_run.text.chars().count() < long_badge.chars().count());
        let badge_rendered_w = badge_run.text.chars().count() as f32 * small_cw;
        assert!(
            badge_rendered_w <= badge_run.rect.w,
            "trimmed badge ({badge_rendered_w}px) must fit its rect ({}px)",
            badge_run.rect.w
        );
        assert!(
            title_run.rect.right() < badge_run.rect.x,
            "title right ({}) must remain strictly left of badge start ({})",
            title_run.rect.right(),
            badge_run.rect.x
        );

        // Wide pane: full badge fits untruncated.
        let mut wide_dl = DisplayList::new(1200.0, 300.0, 1.0);
        draw_deck_frame(
            &mut wide_dl,
            Rect::new(0.0, 0.0, 1200.0, 240.0),
            &DeckFrameSpec {
                title: "Moving lead",
                right_badge: Some(long_badge),
                accent: theme.accent.focus,
                focused: true,
                mode: UiModeKind::Normal,
            },
            &theme,
        );
        assert_eq!(wide_dl.base.texts.len(), 2);
        assert_eq!(wide_dl.base.texts[1].text, long_badge);
    }

    #[test]
    fn deck_tab_bar_renders_tabs_optional_badge_and_right_hint_with_balanced_clips() {
        let theme = Theme::cadence_dark();

        // Empty bar returns early without emitting any draw commands.
        let mut empty_dl = DisplayList::new(640.0, 200.0, 1.0);
        draw_deck_tab_bar(
            &mut empty_dl,
            Rect::new(0.0, 0.0, 0.0, 24.0),
            &DeckTabBarSpec {
                tabs: &[("Audio", true), ("MIDI", false)],
                tab_hits: &[],
                active_accent: theme.accent.focus,
                badge: None,
                right_hint: Some("H/L tab"),
            },
            &theme,
        );
        assert!(empty_dl.base.texts.is_empty());
        assert!(empty_dl.base.commands.is_empty());

        // Wide 3-tab bar with trailing zone badge + right hint renders all items strictly left-to-right.
        let mut rack_dl = DisplayList::new(900.0, 200.0, 1.0);
        draw_deck_tab_bar(
            &mut rack_dl,
            Rect::new(10.0, 10.0, 860.0, 24.0),
            &DeckTabBarSpec {
                tabs: &[("Panel", true), ("Patchbay", false), ("Zones", false)],
                tab_hits: &[],
                active_accent: theme.accent.focus,
                badge: Some(("Z1/4 Kick · C1–C2", theme.accent.routing)),
                right_hint: Some("Drag knobs · Q bind pie · V tab"),
            },
            &theme,
        );
        assert_eq!(rack_dl.base.texts.len(), 5);
        assert_eq!(rack_dl.base.texts[0].text, "Panel");
        assert_eq!(rack_dl.base.texts[1].text, "Patchbay");
        assert_eq!(rack_dl.base.texts[2].text, "Zones");
        assert!(rack_dl.base.texts[3].text.contains("Z1/4"));
        assert!(rack_dl.base.texts[4].text.contains("Drag knobs"));
        for pair in rack_dl.base.texts.windows(2) {
            assert!(
                pair[0].rect.right() <= pair[1].rect.x + 1.0,
                "tab bar items must not overlap: {:?} vs {:?}",
                pair[0].rect,
                pair[1].rect
            );
        }

        // Narrow 2-tab bar omits right hint cleanly when remaining width < 110px.
        let mut narrow_dl = DisplayList::new(260.0, 200.0, 1.0);
        draw_deck_tab_bar(
            &mut narrow_dl,
            Rect::new(0.0, 0.0, 220.0, 24.0),
            &DeckTabBarSpec {
                tabs: &[("Audio", false), ("MIDI", true)],
                tab_hits: &[],
                active_accent: theme.accent.modulation,
                badge: None,
                right_hint: Some("H/L switch tab · r rescan"),
            },
            &theme,
        );
        assert_eq!(narrow_dl.base.texts.len(), 2);
        assert_eq!(narrow_dl.base.texts[0].text, "Audio");
        assert_eq!(narrow_dl.base.texts[1].text, "MIDI");
    }

    #[test]
    fn draw_trail_left_truncates_long_trails_on_one_line_with_balanced_clips() {
        let theme = Theme::cadence_dark();
        let small_cw = theme.char_width(theme.font.small);
        let long_trail: Vec<String> = vec![
            "ARRANGE".into(),
            "PLACEMENT Kick on Kick".into(),
            "PATTERN Kick".into(),
            "PLACEMENT Hats on Hats".into(),
            "PATTERN Hats".into(),
            "PLACEMENT Bass on Bass".into(),
            "PATTERN Bass".into(),
        ];

        // Narrow area (360px -> 348px inner -> 50 chars): drops oldest leading crumbs from the
        // left, prefixes `…  ›  `, retains the 2 rightmost crumbs (47 chars) on one line, and
        // balances push_clip/pop_clip.
        let area = Rect::new(10.0, 40.0, 360.0, 22.0);
        let mut dl = DisplayList::new(640.0, 200.0, 1.0);
        draw_trail(&mut dl, area, &long_trail, &theme);
        assert_eq!(dl.current_clip(), dl.viewport);
        assert_eq!(dl.base.texts.len(), 1);
        let run = &dl.base.texts[0];
        assert!(
            run.text.starts_with("  …  ›  "),
            "expected left-truncated prefix, got {:?}",
            run.text
        );
        assert!(
            run.text.ends_with("PATTERN Bass"),
            "rightmost current crumb must remain visible, got {:?}",
            run.text
        );
        assert!(
            run.text.contains("PLACEMENT Bass on Bass"),
            "recent trailing crumbs that fit must be retained, got {:?}",
            run.text
        );
        assert!(
            run.text.chars().count() as f32 * small_cw <= run.rect.w,
            "trail text ({:?}) must fit on a single line inside {:.1}px",
            run.text,
            run.rect.w
        );
        assert_eq!(run.clip, area.inset(6.0, 0.0));

        // Very narrow area where even the single current crumb overflows trims cleanly with `…`.
        let tight = Rect::new(10.0, 40.0, 140.0, 22.0);
        let mut tight_dl = DisplayList::new(640.0, 200.0, 1.0);
        draw_trail(
            &mut tight_dl,
            tight,
            &["PATTERN Extremely Long Arpeggio Lead".into()],
            &theme,
        );
        assert_eq!(tight_dl.current_clip(), tight_dl.viewport);
        assert_eq!(tight_dl.base.texts.len(), 1);
        let tight_run = &tight_dl.base.texts[0];
        assert!(
            tight_run.text.ends_with('…'),
            "overlong single crumb must trim with ellipsis, got {:?}",
            tight_run.text
        );
        assert!(
            tight_run.text.chars().count() as f32 * small_cw <= tight_run.rect.w,
            "trimmed single crumb must fit on one line"
        );

        // Wide area renders the full trail untruncated.
        let wide = Rect::new(10.0, 40.0, 1000.0, 22.0);
        let mut wide_dl = DisplayList::new(1200.0, 200.0, 1.0);
        draw_trail(
            &mut wide_dl,
            wide,
            &["ARRANGE".into(), "PATTERN Kick".into()],
            &theme,
        );
        assert_eq!(wide_dl.current_clip(), wide_dl.viewport);
        assert_eq!(wide_dl.base.texts[0].text, "  ARRANGE  ›  PATTERN Kick");
    }

    fn busy_chrome_view() -> ChromeView {
        ChromeView {
            theme: cadence_core::config::ThemeId::CadenceDark,
            font_family: cadence_core::config::FontFamily::default(),
            ui_scale: cadence_core::config::UI_SCALE_DEFAULT,
            title: "Midnight Analog Polyphony Arrangement Study With Extended Working Subtitle"
                .into(),
            dirty: true,
            audio_status: "CoreAudio · MacBook Pro Speakers · 48.0 kHz · 256 smp".into(),
            audio_health: cadence_core::runtime::AudioHealth {
                cpu_load: 0.34,
                peak_cpu_load: 0.48,
                ..cadence_core::runtime::AudioHealth::default()
            },
            ready: true,
            follow_mode: FollowMode::Active,
            source_label: "SONG",
            playing: true,
            bpm: 128.0,
            time_signature: "4/4".into(),
            song_step: 64,
            song_step_smooth: Some(64.25),
            bar: 5,
            beat: 1,
            substep: 1,
            root_note: "C".into(),
            scale_name: "Minor",
            song_context: Some("follows Harmony · swing 18% · Intro".into()),
            loop_label: "loop 1–8".into(),
            live_timing_label: "1 bar".into(),
            live_timing_cycle: false,
            live_edits_on_launch: false,
            override_count: 2,
            pending_count: 1,
            staged_count: None,
            end_rule_label: Some("loop"),
            take_armed: false,
            take_recording: None,
            take_capped: false,
            recording_phase: CapturePhase::Idle,
            recording_badge: None,
            audition_badge: None,
            input_active: false,
            input_monitoring: false,
            input_peak: [0.0, 0.0],
            input_meter: cadence_app::view::StereoMeterNorms::default(),
            input_clipped: false,
            from_here: true,
            jam_active: true,
            midi_port: Some("Launchkey Mini MK3".into()),
            midi_out_port: Some("Launchkey Mini MK3".into()),
            midi_learning: false,
            midi_recording: false,
            midi_cc_last_recorded: None,
            midi_last: Some("CC74 92".into()),
            active_macro_count: 3,
            active_macro_automated: 1,
            live_values: 2,
            output_observed: true,
            show_dsp_cpu: true,
            show_compact_meter: true,
            peak_left: 0.65,
            peak_right: 0.72,
            master_meter: cadence_app::view::StereoMeterNorms::from_peaks([0.65, 0.72]),
            master_peak_left_db: " -3.7".into(),
            master_peak_right_db: " -2.9".into(),
            master_clipped: false,
            master_hot: true,
            mode_name: "STUDIO",
            mode_kind: UiModeKind::Normal,
            mode_badge_tone: ChromeModeBadgeTone::Focus,
            pending_key_count: None,
            chain: "Arrange · Placements · Lead Lane · Placement 04 · Pattern Moving Lead · Rack Acid Synth · Master Bus".into(),
            search_line: None,
            hints: vec![
                ("Drag".into(), "move".into()),
                ("C".into(), "create".into()),
                ("D/X".into(), "dup/del".into()),
                ("W/S".into(), "mute/solo".into()),
                ("R".into(), "edit".into()),
                ("A".into(), "audition".into()),
                ("F".into(), "fit".into()),
                ("V/Q".into(), "lens/pie".into()),
            ],
            status: "Copied 16 note steps (bars 1–2) to clipboard · press Cmd/Ctrl+V to paste or Shift+Click to extend".into(),
            status_alert: false,
            trail: Vec::new(),
            has_back_history: false,
        }
    }

    #[test]
    fn header_and_footer_clamp_metadata_chain_and_status_within_narrow_viewport_bounds() {
        let theme = Theme::cadence_dark();
        let small_cw = theme.char_width(theme.font.small);
        let body_cw = theme.char_width(theme.font.body);
        let title_cw = theme.char_width(theme.font.title);
        let chrome = busy_chrome_view();

        // 1. Empty header/footer areas exit early without unbalancing clips.
        let mut empty_dl = DisplayList::new(1024.0, 768.0, 1.0);
        draw_header(
            &mut empty_dl,
            Rect::new(0.0, 0.0, 0.0, 54.0),
            &chrome,
            Some(WorkspacePreset::Compose),
            &theme,
        );
        draw_footer(
            &mut empty_dl,
            Rect::new(0.0, 712.0, 1024.0, 0.0),
            &chrome,
            &theme,
        );
        assert!(empty_dl.base.texts.is_empty());
        assert_eq!(empty_dl.current_clip(), empty_dl.viewport);

        // 2. Narrow 1024px header clamps row-1 title/info and row-2 meta strictly inside bounds.
        let header_area = Rect::new(0.0, 0.0, 1024.0, 54.0);
        let mut hdr_dl = DisplayList::new(1024.0, 768.0, 1.0);
        draw_header(
            &mut hdr_dl,
            header_area,
            &chrome,
            Some(WorkspacePreset::Compose),
            &theme,
        );
        assert_eq!(hdr_dl.current_clip(), hdr_dl.viewport);
        for run in &hdr_dl.base.texts {
            assert!(
                run.rect.x >= header_area.x - 0.01
                    && run.rect.right() <= header_area.right() + 0.01
                    && run.rect.y >= header_area.y - 0.01
                    && run.rect.bottom() <= header_area.bottom() + 0.01,
                "header text {:?} overflows header_area {:?}: {:?}",
                run.text,
                header_area,
                run.rect
            );
        }

        let title_run = hdr_dl
            .base
            .texts
            .iter()
            .find(|r| (r.size - theme.font.title).abs() < 0.01)
            .expect("header title text");
        let info_run = hdr_dl
            .base
            .texts
            .iter()
            .find(|r| r.align == TextAlign::Right && r.rect.y < 26.0)
            .expect("header audio info text");
        assert!(
            title_run.text.ends_with('…'),
            "long title must trim with ellipsis on 1024px, got {:?}",
            title_run.text
        );
        assert!(
            title_run.text.chars().count() as f32 * title_cw <= title_run.rect.w + 0.01,
            "trimmed title must fit its rect"
        );
        assert!(
            title_run.rect.right() < info_run.rect.x,
            "title right ({}) must remain strictly left of info ({})",
            title_run.rect.right(),
            info_run.rect.x
        );

        let meta_run = hdr_dl
            .base
            .texts
            .iter()
            .find(|r| (r.size - theme.font.body).abs() < 0.01 && r.align == TextAlign::Left)
            .expect("header row-2 metadata text");
        let dsp_run = hdr_dl
            .base
            .texts
            .iter()
            .find(|r| r.text.starts_with("DSP"))
            .expect("header row-2 DSP pill text");
        assert!(
            meta_run.text.starts_with("SONG") && meta_run.text.ends_with('…'),
            "overflowing row-2 meta must trim cleanly with ellipsis, got {:?}",
            meta_run.text
        );
        assert!(
            meta_run.text.chars().count() as f32 * body_cw <= meta_run.rect.w + 0.01,
            "trimmed row-2 meta ({:.1}px) must fit its rect ({:.1}px)",
            meta_run.text.chars().count() as f32 * body_cw,
            meta_run.rect.w
        );
        assert!(
            meta_run.rect.right() < dsp_run.rect.x,
            "row-2 meta right ({}) must stay strictly left of DSP cluster ({})",
            meta_run.rect.right(),
            dsp_run.rect.x
        );

        // 3. Narrow 1024px footer clamps chain and status without collision or edge bleed.
        let footer_area = Rect::new(0.0, 712.0, 1024.0, 56.0);
        let mut ftr_dl = DisplayList::new(1024.0, 768.0, 1.0);
        draw_footer(&mut ftr_dl, footer_area, &chrome, &theme);
        assert_eq!(ftr_dl.current_clip(), ftr_dl.viewport);
        for run in &ftr_dl.base.texts {
            assert!(
                run.rect.x >= footer_area.x - 0.01
                    && run.rect.right() <= footer_area.right() + 0.01
                    && run.rect.y >= footer_area.y - 0.01
                    && run.rect.bottom() <= footer_area.bottom() + 0.01,
                "footer text {:?} overflows footer_area {:?}: {:?}",
                run.text,
                footer_area,
                run.rect
            );
        }

        let bot_y_threshold = footer_area.y + 26.0;
        let chain_run = ftr_dl
            .base
            .texts
            .iter()
            .find(|r| r.rect.y >= bot_y_threshold && r.align == TextAlign::Left)
            .expect("footer chain text");
        let status_run = ftr_dl
            .base
            .texts
            .iter()
            .find(|r| r.rect.y >= bot_y_threshold && r.align == TextAlign::Right)
            .expect("footer status text");
        assert!(
            chain_run.text.ends_with('…'),
            "long chain must trim with ellipsis on 1024px, got {:?}",
            chain_run.text
        );
        assert!(
            status_run.text.ends_with('…'),
            "long status must trim with ellipsis on 1024px, got {:?}",
            status_run.text
        );
        assert!(
            chain_run.text.chars().count() as f32 * small_cw <= chain_run.rect.w + 0.01,
            "trimmed chain ({:.1}px) must fit its rect ({:.1}px)",
            chain_run.text.chars().count() as f32 * small_cw,
            chain_run.rect.w
        );
        assert!(
            status_run.text.chars().count() as f32 * small_cw <= status_run.rect.w + 0.01,
            "trimmed status ({:.1}px) must fit its rect ({:.1}px)",
            status_run.text.chars().count() as f32 * small_cw,
            status_run.rect.w
        );
        assert!(
            chain_run.rect.right() + 10.0 <= status_run.rect.x,
            "chain right ({}) must remain strictly separated from status ({})",
            chain_run.rect.right(),
            status_run.rect.x
        );

        // 4. Short chain yields unused horizontal slack so a longer status fits untruncated.
        let mut slack_chrome = chrome;
        slack_chrome.chain = "Pattern: Motif".into();
        let mut slack_dl = DisplayList::new(1024.0, 768.0, 1.0);
        draw_footer(&mut slack_dl, footer_area, &slack_chrome, &theme);
        assert_eq!(slack_dl.current_clip(), slack_dl.viewport);
        let slack_chain = slack_dl
            .base
            .texts
            .iter()
            .find(|r| r.rect.y >= bot_y_threshold && r.align == TextAlign::Left)
            .expect("slack chain");
        let slack_status = slack_dl
            .base
            .texts
            .iter()
            .find(|r| r.rect.y >= bot_y_threshold && r.align == TextAlign::Right)
            .expect("slack status");
        assert_eq!(slack_chain.text, slack_chrome.chain);
        assert_eq!(slack_status.text, slack_chrome.status);
        assert!(slack_chain.rect.right() + 10.0 <= slack_status.rect.x);
    }
}
