//! Top transport chrome bar, deck frames, breadcrumb trail, and bottom mode/hints/status strip.
use crate::decks::output::dsp_cpu_color;
use crate::display::{DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{ChromeHit, HitTarget};
use crate::theme::{Color, Theme};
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
    let pad_x = theme.scale_px(12.0).max(8.0);
    let available = max_right - *cursor_x;
    let label =
        crate::display::trim_label(label, ((available - pad_x) / small_cw).floor() as usize);
    let w = (label.chars().count() as f32 * small_cw + pad_x).max(theme.scale_px(38.0));
    if w > available || label.is_empty() {
        return None;
    }
    let pill_h = (row.h - 2.0).max(14.0);
    let pill_y = row.y + (row.h - pill_h) * 0.5;
    let rect = Rect::new(*cursor_x, pill_y, w, pill_h);
    let (fill, _, fg) = theme.pill_colors(accent, false);
    dl.panel(
        rect,
        fill,
        theme.focus_ring(accent),
        theme.radii.pill,
        theme.stroke.hairline,
        glow,
    );
    dl.text(
        rect.inset(4.0, 0.0),
        label,
        theme.font.caption,
        true,
        fg,
        TextAlign::Center,
    );
    *cursor_x += w + 5.0;
    Some(rect)
}

/// Format a compact single peak readout from the hotter of left/right master channels.
fn compact_master_db_label(chrome: &ChromeView) -> String {
    let l = chrome.master_peak_left_db.trim();
    let r = chrome.master_peak_right_db.trim();
    if l == "-inf" && r == "-inf" {
        return "-- dB".into();
    }
    let lv = l.parse::<f32>().ok();
    let rv = r.parse::<f32>().ok();
    match (lv, rv) {
        (Some(a), Some(b)) => format!("{:+.1} dB", a.max(b)),
        (Some(a), None) => format!("{a:+.1} dB"),
        (None, Some(b)) => format!("{b:+.1} dB"),
        (None, None) => format!("{l} dB"),
    }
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
        let s = theme.ui_scale();
        dl.quad_full(
            area,
            QuadStyle::gradient(theme.surface.header, theme.surface.recessed),
        );
        dl.fill(
            Rect::new(area.x, area.bottom() - 1.0, area.w, 1.0),
            theme.border.hairline,
        );

        let pad_x = theme.scale_px(10.0).max(6.0);
        let pill_h = (area.h - theme.scale_px(10.0).max(6.0)).clamp(16.0, (area.h - 4.0).max(16.0));
        let row = Rect::new(
            area.x + pad_x,
            area.y + (area.h - pill_h) * 0.5,
            (area.w - pad_x * 2.0).max(0.0),
            pill_h,
        );
        if row.is_empty() {
            return;
        }

        let pill_font = theme.font.caption;
        let pill_cw = theme.char_width(pill_font).max(1.0);
        let micro_font = theme.font.micro;
        let micro_cw = theme.char_width(micro_font).max(1.0);
        let gap = theme.scale_px(6.0).max(4.0);

        // ── RIGHT CLUSTER (packed right-to-left) ──
        let mut right_x = row.right();

        // 1. `[?]` Help pill
        let help_w = pill_h.max(theme.scale_px(22.0));
        let help_rect = Rect::new(right_x - help_w, row.y, help_w, pill_h);
        dl.panel(
            help_rect,
            theme.surface.recessed,
            theme.border.hairline,
            pill_h * 0.5,
            theme.stroke.hairline,
            theme.glow.none,
        );
        dl.text(
            help_rect,
            "?",
            pill_font,
            true,
            theme.text.secondary,
            TextAlign::Center,
        );
        dl.push_hit_rect(help_rect, HitTarget::Chrome(ChromeHit::HelpOpen));
        right_x = help_rect.x - gap;

        // 2. Compact Follow toggle pill
        let follow_label = match chrome.follow_mode {
            FollowMode::Off => "Follow",
            FollowMode::Active => "● Follow",
            FollowMode::Suspended => "○ Follow",
        };
        let follow_w = (follow_label.chars().count() as f32 * pill_cw + theme.scale_px(14.0))
            .max(theme.scale_px(54.0));
        if right_x - follow_w > row.x + theme.scale_px(180.0) {
            let follow_rect = Rect::new(right_x - follow_w, row.y, follow_w, pill_h);
            let (follow_bg, follow_border, follow_fg) = match chrome.follow_mode {
                FollowMode::Off => (
                    theme.surface.recessed,
                    theme.border.hairline,
                    theme.text.muted,
                ),
                FollowMode::Active => {
                    let (bg, _, fg) = theme.pill_colors(theme.accent.playhead, false);
                    (bg, theme.subtle_border(theme.accent.playhead), fg)
                }
                FollowMode::Suspended => {
                    let (bg, _, fg) = theme.pill_colors(theme.accent.warning_key, false);
                    (bg, theme.subtle_border(theme.accent.warning_key), fg)
                }
            };
            dl.panel(
                follow_rect,
                follow_bg,
                follow_border,
                pill_h * 0.5,
                theme.stroke.hairline,
                theme.glow.none,
            );
            dl.text(
                follow_rect.inset(4.0, 0.0),
                follow_label,
                pill_font,
                chrome.follow_mode != FollowMode::Off,
                follow_fg,
                TextAlign::Center,
            );
            dl.push_hit_rect(follow_rect, HitTarget::Chrome(ChromeHit::FollowToggle));
            right_x = follow_rect.x - gap;
        }

        // 3. Compact Master dB + Stereo Meter capsule (clickable ClipClear)
        let db_str = compact_master_db_label(chrome);
        let db_w = (8.0 * pill_cw + theme.scale_px(8.0)).ceil();
        let show_meter_bar = chrome.show_compact_meter && row.w >= 720.0 * s;
        let meter_bar_w = if show_meter_bar {
            theme.scale_px(48.0).clamp(38.0, 72.0)
        } else {
            0.0
        };
        let master_w = db_w
            + if show_meter_bar {
                meter_bar_w + 8.0
            } else {
                4.0
            };
        if right_x - master_w > row.x + theme.scale_px(140.0) {
            let mcap = Rect::new(right_x - master_w, row.y, master_w, pill_h);
            let mborder = if chrome.master_clipped {
                theme.focus_ring(theme.meter.clip)
            } else if chrome.master_hot {
                theme.focus_ring(theme.meter.hot)
            } else {
                theme.border.hairline
            };
            dl.panel(
                mcap,
                theme.surface.recessed,
                mborder,
                pill_h * 0.5,
                theme.stroke.hairline,
                if chrome.master_clipped {
                    theme.glow.clip * 0.25
                } else {
                    0.0
                },
            );
            let mut mx = mcap.x + 6.0;
            if show_meter_bar {
                let bar_h = (pill_h - 8.0).clamp(8.0, 14.0);
                let mi = Rect::new(mx, mcap.y + (mcap.h - bar_h) * 0.5, meter_bar_w, bar_h);
                StereoMeter::from_norms(chrome.master_meter)
                    .hot(chrome.master_hot)
                    .clipped(chrome.master_clipped)
                    .is_master(true)
                    .observed(chrome.output_observed)
                    .orientation(MeterOrientation::Horizontal)
                    .channel_gap(1.5)
                    .show_graticules(false)
                    .draw(dl, mi, theme);
                mx = mi.right() + 5.0;
            }
            let meter_col = if chrome.master_clipped {
                theme.meter.clip
            } else if chrome.master_hot {
                theme.meter.hot
            } else {
                theme.text.secondary
            };
            let db_rect = Rect::new(mx, mcap.y, (mcap.right() - mx - 5.0).max(16.0), mcap.h);
            dl.text(
                db_rect,
                db_str,
                pill_font,
                chrome.master_clipped,
                meter_col,
                TextAlign::Right,
            );
            dl.push_hit_rect(mcap, HitTarget::Chrome(ChromeHit::ClipClear));
            right_x = mcap.x - gap;
        }

        // 4. Health / Clip / Overload alert pill — ONLY shown when unhealthy or clipping/hot.
        let alert_pill: Option<(String, Color, f32, bool)> = if chrome.audio_health.failed {
            Some((
                "!AUDIO".into(),
                theme.accent.alert,
                theme.glow.clip * 0.4,
                false,
            ))
        } else if !chrome.ready {
            Some(("!ASSETS".into(), theme.accent.alert, 0.24, false))
        } else if chrome.master_clipped {
            Some((
                "!CLIP".into(),
                theme.meter.clip,
                theme.glow.clip * 0.4,
                true,
            ))
        } else if chrome.audio_health.overloaded || chrome.audio_health.cpu_load >= 0.70 {
            let pct = (chrome.audio_health.cpu_load.max(0.0) * 100.0)
                .round()
                .min(999.0);
            Some((
                format!("DSP {pct:.0}%"),
                dsp_cpu_color(
                    chrome.audio_health.cpu_load,
                    chrome.audio_health.overloaded,
                    theme,
                ),
                0.22,
                false,
            ))
        } else if chrome.audio_health.xrun_count > 0 {
            Some((
                format!("XRUN {}", chrome.audio_health.xrun_count),
                theme.accent.warning_key,
                0.16,
                false,
            ))
        } else if chrome.master_hot {
            Some(("HOT".into(), theme.meter.hot, 0.16, true))
        } else {
            None
        };
        if let Some((label, accent, glow, is_clip)) = alert_pill {
            let aw = (label.chars().count() as f32 * micro_cw + theme.scale_px(12.0))
                .clamp(theme.scale_px(38.0), theme.scale_px(96.0));
            if right_x - aw > row.x + theme.scale_px(120.0) {
                let arect = Rect::new(right_x - aw, row.y, aw, pill_h);
                let (bg, _, fg) = theme.pill_colors(accent, false);
                dl.panel(
                    arect,
                    bg,
                    theme.focus_ring(accent),
                    pill_h * 0.5,
                    theme.stroke.hairline,
                    glow,
                );
                dl.text(arect, label, micro_font, true, fg, TextAlign::Center);
                if is_clip {
                    dl.push_hit_rect(arect, HitTarget::Chrome(ChromeHit::ClipClear));
                }
                right_x = arect.x - gap;
            }
        }

        // ── CENTER CLUSTER: Workspace Preset Pills + `+ Tile` ──
        let preset_pad = theme.scale_px(14.0).max(10.0);
        let preset_widths: [f32; 4] = WorkspacePreset::ALL.map(|p| {
            (p.label().chars().count() as f32 * pill_cw + preset_pad).max(theme.scale_px(44.0))
        });
        let add_label = "+ Tile";
        let add_w =
            (add_label.chars().count() as f32 * pill_cw + preset_pad).max(theme.scale_px(44.0));
        let pill_gap = theme.scale_px(4.0).max(3.0);
        let center_group_w: f32 = preset_widths.iter().sum::<f32>() + add_w + pill_gap * 4.0 + 4.0;

        let live_pill_count = usize::from(chrome.recording_badge.is_some())
            + usize::from(chrome.audition_badge.is_some())
            + usize::from(chrome.take_armed)
            + usize::from(chrome.midi_recording)
            + usize::from(chrome.staged_count.is_some())
            + usize::from(chrome.active_macro_count > 0)
            + usize::from(chrome.midi_learning);
        let min_left_reserve = theme.scale_px(220.0) + (live_pill_count.min(4) as f32) * 34.0 * s;
        let show_presets =
            row.w >= 760.0 * s && row.x + min_left_reserve + center_group_w + 16.0 <= right_x;

        let max_left_right = if show_presets {
            let ideal_x = row.x + (row.w - center_group_w) * 0.5;
            let min_x = row.x + min_left_reserve;
            let max_x = (right_x - center_group_w - gap).max(min_x);
            let mut px = ideal_x.clamp(min_x, max_x);
            let gx0 = px;
            for (preset, w) in WorkspacePreset::ALL.into_iter().zip(preset_widths) {
                let r = Rect::new(px, row.y, w, pill_h);
                let active = active_preset == Some(preset);
                let (bg, border, fg) = if active {
                    theme.pill_colors(theme.accent.focus, true)
                } else {
                    (
                        theme.surface.recessed,
                        theme.border.hairline,
                        theme.text.secondary,
                    )
                };
                dl.panel(
                    r,
                    bg,
                    border,
                    pill_h * 0.5,
                    theme.stroke.hairline,
                    if active {
                        theme.glow.active
                    } else {
                        theme.glow.none
                    },
                );
                dl.text(r, preset.label(), pill_font, active, fg, TextAlign::Center);
                dl.push_hit_rect(r, HitTarget::Chrome(ChromeHit::PresetPill(preset)));
                px += w + pill_gap;
            }
            px += 4.0;
            let add_r = Rect::new(px, row.y, add_w, pill_h);
            dl.panel(
                add_r,
                theme.surface.recessed,
                theme.border.hairline,
                pill_h * 0.5,
                theme.stroke.hairline,
                theme.glow.none,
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
            (gx0 - gap * 1.5).max(row.x)
        } else {
            (right_x - gap).max(row.x)
        };

        // ── LEFT CLUSTER: Brand Mark + Play/Pause + Active Badges + Compact Transport Pill ──
        let mut cursor_x = row.x;

        // 1. CADENCE mark
        let brand = "CADENCE";
        let brand_w = (brand.chars().count() as f32 * theme.char_width(theme.font.body) + 4.0)
            .min((max_left_right - cursor_x).max(0.0));
        if brand_w >= 40.0 {
            dl.text(
                Rect::new(cursor_x, row.y, brand_w, pill_h),
                brand,
                theme.font.body,
                true,
                theme.accent.focus,
                TextAlign::Left,
            );
            cursor_x += brand_w + gap;
        }

        // 2. Play/Pause toggle button
        let play_w = (pill_h + 4.0).max(theme.scale_px(24.0));
        if cursor_x + play_w <= max_left_right {
            let play_rect = Rect::new(cursor_x, row.y, play_w, pill_h);
            let play_color = if chrome.playing {
                theme.accent.playhead
            } else {
                theme.text.secondary
            };
            let (play_fill, play_border) = if chrome.playing {
                (
                    theme.tint_surface(play_color, 0.34),
                    theme.focus_ring(play_color),
                )
            } else {
                (theme.surface.recessed, theme.border.hairline)
            };
            dl.panel(
                play_rect,
                play_fill,
                play_border,
                pill_h * 0.5,
                theme.stroke.hairline,
                if chrome.playing {
                    theme.glow.playhead * 0.35
                } else {
                    0.0
                },
            );
            dl.text(
                play_rect,
                if chrome.playing { "▶" } else { "■" },
                pill_font,
                true,
                play_color,
                TextAlign::Center,
            );
            dl.push_hit_rect(play_rect, HitTarget::Chrome(ChromeHit::PlayToggle));
            cursor_x = play_rect.right() + gap;
        }

        // 3. Compact Transport Pill (`001.1.1 · 128.0 BPM · D4 Minor · loop`) clickable → SongPropsOpen
        let timecode = format!("{:03}.{}.{}", chrome.bar, chrome.beat, chrome.substep);
        let bpm_txt = format!("{:.1} BPM", chrome.bpm);
        let key_txt = format!("{} {}", chrome.root_note, chrome.scale_name);
        let full_transport = format!("{timecode} · {bpm_txt} · {key_txt} · {}", chrome.loop_label);
        let med_transport = format!("{timecode} · {bpm_txt} · {key_txt}");
        let min_transport = format!("{timecode} · {bpm_txt}");

        let avail_for_left = (max_left_right - cursor_x).max(0.0);
        // Keep the core `001.1.1 · 128.0 BPM` readout legible whenever space allows; yield
        // extra width to live capture/audition/macro pills only beyond the core transport pill.
        let transport_pad = theme.scale_px(16.0).max(12.0);
        let min_transport_w =
            (min_transport.chars().count() as f32 * pill_cw + transport_pad).min(avail_for_left);
        let transport_budget = if live_pill_count >= 3 {
            min_transport_w
        } else if live_pill_count > 0 {
            (avail_for_left * 0.62).max(min_transport_w)
        } else {
            avail_for_left
        };
        let chosen_transport = [full_transport, med_transport, min_transport]
            .into_iter()
            .find(|s| (s.chars().count() as f32 * pill_cw + transport_pad) <= transport_budget)
            .unwrap_or_else(|| {
                trim_to_width(
                    &format!("{timecode} · {bpm_txt}"),
                    (transport_budget - transport_pad).max(0.0),
                    pill_font,
                    theme,
                )
            });
        let tw =
            (chosen_transport.chars().count() as f32 * pill_cw + transport_pad).min(avail_for_left);
        if !chosen_transport.is_empty() && tw >= theme.scale_px(56.0) {
            let trect = Rect::new(cursor_x, row.y, tw, pill_h);
            dl.panel(
                trect,
                theme.surface.recessed,
                theme.border.hairline,
                pill_h * 0.5,
                theme.stroke.hairline,
                theme.glow.none,
            );
            dl.text(
                trect.inset(6.0, 0.0),
                chosen_transport,
                pill_font,
                false,
                theme.text.primary,
                TextAlign::Center,
            );
            dl.push_hit_rect(trect, HitTarget::Chrome(ChromeHit::SongPropsOpen));
            cursor_x = trect.right() + gap;
        }

        // 4. Transient live capture / audition / macro badges (shown strictly when active).
        let mut draw_live_pill =
            |label: String, accent: Color, glow: f32, hit: Option<HitTarget>| {
                if let Some(pill_rect) = draw_chrome_pill(
                    dl,
                    row,
                    &mut cursor_x,
                    max_left_right,
                    pill_cw,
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
        if let Some(badge) = &chrome.recording_badge {
            let (accent, glow) = match chrome.recording_phase {
                CapturePhase::Recording => (theme.accent.alert, 0.30),
                CapturePhase::Armed => (theme.accent.warning_key, 0.22),
                CapturePhase::Finishing => (theme.accent.routing, 0.18),
                CapturePhase::Idle => (theme.accent.focus, 0.12),
            };
            draw_live_pill(
                badge.clone(),
                accent,
                glow,
                Some(HitTarget::Chrome(ChromeHit::RecordBadge(DeckKind::Sample))),
            );
        }
        if let Some(badge) = &chrome.audition_badge {
            draw_live_pill(
                badge.clone(),
                theme.accent.audition,
                0.22,
                Some(HitTarget::Chrome(ChromeHit::AuditionBadge)),
            );
        }
        if chrome.take_armed {
            let lbl = match chrome.take_recording {
                Some(n) if chrome.take_capped => format!("● CAP ({n})"),
                Some(n) => format!("● TAKE ({n})"),
                None if chrome.playing => "● TAKE".into(),
                None => "TAKE ARM".into(),
            };
            draw_live_pill(
                lbl,
                if chrome.playing || chrome.take_capped {
                    theme.accent.alert
                } else {
                    theme.accent.warning_key
                },
                0.24,
                Some(HitTarget::Chrome(ChromeHit::RecordBadge(DeckKind::Take))),
            );
        }
        if chrome.midi_recording {
            draw_live_pill(
                "● MIDI".into(),
                theme.accent.alert,
                0.26,
                Some(HitTarget::Chrome(ChromeHit::RecordBadge(DeckKind::Midi))),
            );
        }
        if let Some(n) = chrome.staged_count {
            draw_live_pill(format!("◇ {n}"), theme.accent.modulation, 0.22, None);
        }
        if chrome.active_macro_count > 0 {
            let lbl = format!("◈ M{}", chrome.active_macro_count);
            let accent = if chrome.active_macro_automated > 0 {
                theme.accent.modulation
            } else {
                theme.accent.focus
            };
            draw_live_pill(
                lbl,
                accent,
                0.14,
                Some(HitTarget::Chrome(ChromeHit::MacroBadge)),
            );
        }
        if chrome.midi_learning {
            draw_live_pill("◉ LEARN".into(), theme.accent.warning_key, 0.24, None);
        }
    });
}

const TRAIL_SEP: &str = " › ";
const TRAIL_ELLIPSIS_PREFIX: &str = "… › ";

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

    let full = trail.join(TRAIL_SEP);
    if full.chars().count() <= max_chars {
        let spans = collect_spans(0, 0);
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
    } else {
        let trimmed = crate::display::trim_label(current, max_chars);
        let len = trimmed.chars().count();
        (trimmed, vec![(last_idx, 0, len)])
    }
}

/// Draw clickable navigation breadcrumbs inline inside the bottom echo bar (zero vertical jump),
/// returning the horizontal width consumed in logical pixels.
fn draw_trail_inline(
    dl: &mut DisplayList,
    area: Rect,
    trail: &[String],
    font: f32,
    theme: &Theme,
) -> f32 {
    if trail.is_empty() || area.w < 24.0 || area.h <= 0.0 {
        return 0.0;
    }
    let cw = theme.char_width(font).max(1.0);
    let pad_x = theme.scale_px(6.0).max(4.0);
    let inner_w = (area.w - pad_x * 2.0).max(0.0);
    let max_chars = (inner_w / cw).floor().max(0.0) as usize;
    let (text, spans) = fit_trail_layout(trail, max_chars);
    if text.is_empty() {
        return 0.0;
    }
    let text_w = (text.chars().count() as f32 * cw).min(inner_w);
    let pill_w = (text_w + pad_x * 2.0).min(area.w);
    let pill_rect = Rect::new(area.x, area.y, pill_w, area.h);
    let text_rect = Rect::new(area.x + pad_x, area.y, text_w, area.h);

    dl.with_clip(pill_rect, |dl| {
        dl.panel(
            pill_rect,
            theme.surface.recessed,
            theme.border.hairline,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.none,
        );
        dl.text(
            text_rect,
            text,
            font,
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
                    Rect::new(x, pill_rect.y, w, pill_rect.h),
                    HitTarget::Chrome(ChromeHit::TrailCrumb(crumb_idx)),
                );
            }
        }
    });
    pill_w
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

        let pad_x = theme.scale_px(10.0).max(6.0);
        let pill_h = (area.h - 6.0).clamp(14.0, area.h);
        let row = Rect::new(
            area.x + pad_x,
            area.y + (area.h - pill_h) * 0.5,
            (area.w - pad_x * 2.0).max(0.0),
            pill_h,
        );
        if row.is_empty() {
            return;
        }

        let font = theme.font.caption;
        let cw = theme.char_width(font).max(1.0);
        let gap = theme.scale_px(8.0).max(5.0);

        // 1. Left: compact studio mode pill (`STUDIO` / `COMPOSE` / `JAM`).
        let mode_text = match chrome.pending_key_count {
            Some(n) => format!("{} · {n}", chrome.mode_name),
            None => chrome.mode_name.to_string(),
        };
        let mode_w = (mode_text.chars().count() as f32 * cw + theme.scale_px(14.0))
            .clamp(theme.scale_px(56.0), theme.scale_px(160.0));
        let mode_rect = Rect::new(row.x, row.y, mode_w, pill_h);
        let (mode_accent, mode_border_w, mode_glow) = match chrome.mode_badge_tone {
            ChromeModeBadgeTone::Jam => (theme.accent.jam, 1.2, theme.glow.jam_border * 0.45),
            ChromeModeBadgeTone::Edit => (theme.accent.edit, 1.2, theme.glow.edit_border * 0.45),
            ChromeModeBadgeTone::ValueEntry => {
                (theme.accent.edit, 1.2, theme.glow.edit_border * 0.35)
            }
            ChromeModeBadgeTone::Stage => (theme.accent.jam, 1.0, 0.14),
            ChromeModeBadgeTone::CommandModal => (theme.accent.warning_key, 1.0, 0.14),
            ChromeModeBadgeTone::Focus => (theme.accent.focus, 1.0, 0.08),
        };
        let (mode_bg, _, mode_fg) = theme.pill_colors(mode_accent, false);
        dl.panel(
            mode_rect,
            mode_bg,
            theme.subtle_border(mode_accent),
            theme.radii.badge,
            mode_border_w,
            mode_glow,
        );
        dl.text(mode_rect, mode_text, font, true, mode_fg, TextAlign::Center);
        dl.push_hit_rect(mode_rect, HitTarget::Chrome(ChromeHit::ModeToggle));

        // 2. Right: compact Palette pill + clickable Project name / dirty dot.
        let mut right_x = row.right();
        let pal_label = "Palette";
        let pal_w = (pal_label.chars().count() as f32 * cw + theme.scale_px(12.0))
            .max(theme.scale_px(54.0));
        if right_x - pal_w > mode_rect.right() + theme.scale_px(80.0) {
            let pal_r = Rect::new(right_x - pal_w, row.y, pal_w, pill_h);
            dl.panel(
                pal_r,
                theme.surface.recessed,
                theme.border.hairline,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.none,
            );
            dl.text(
                pal_r,
                pal_label,
                font,
                false,
                theme.text.muted,
                TextAlign::Center,
            );
            dl.push_hit_rect(pal_r, HitTarget::Chrome(ChromeHit::PaletteOpen));
            right_x = pal_r.x - gap;
        }

        let project_prefix = if chrome.dirty { "● " } else { "" };
        let project_full = format!("{project_prefix}{}", chrome.title);
        let max_proj_w =
            ((right_x - mode_rect.right() - gap * 2.0) * 0.30).clamp(0.0, theme.scale_px(180.0));
        let proj_trimmed = trim_to_width(&project_full, max_proj_w, font, theme);
        if !proj_trimmed.is_empty() && max_proj_w >= theme.scale_px(40.0) {
            let proj_w = (proj_trimmed.chars().count() as f32 * cw + 6.0).min(max_proj_w);
            let proj_r = Rect::new(right_x - proj_w, row.y, proj_w, pill_h);
            dl.text(
                proj_r,
                proj_trimmed,
                font,
                chrome.dirty,
                if chrome.dirty {
                    theme.accent.warning_key
                } else {
                    theme.text.muted
                },
                TextAlign::Right,
            );
            dl.push_hit_rect(proj_r, HitTarget::Chrome(ChromeHit::FileHubOpen));
            right_x = proj_r.x - gap;
        }

        // 3. Middle: active search input OR live 1-line status echo OR quiet chain echo.
        let mid_rect = Rect::new(
            mode_rect.right() + gap,
            row.y,
            (right_x - mode_rect.right() - gap).max(0.0),
            pill_h,
        );
        if mid_rect.w < 24.0 {
            return;
        }
        if let Some(search) = &chrome.search_line {
            dl.panel(
                mid_rect,
                theme.surface.recessed,
                theme.focus_ring(theme.accent.focus),
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.subtle,
            );
            let srect = mid_rect.inset(6.0, 0.0);
            let stext = trim_to_width(&format!("/{search}▏"), srect.w, font, theme);
            if !stext.is_empty() {
                dl.text(
                    srect,
                    stext,
                    font,
                    true,
                    theme.accent.focus,
                    TextAlign::Left,
                );
            }
        } else {
            let show_trail =
                chrome.trail.len() > 1 || (chrome.has_back_history && !chrome.trail.is_empty());
            let echo_rect = if show_trail {
                let trail_budget = if chrome.status.is_empty() {
                    mid_rect.w
                } else {
                    (mid_rect.w * 0.48)
                        .max(theme.scale_px(140.0))
                        .min(mid_rect.w)
                };
                let used = draw_trail_inline(
                    dl,
                    Rect::new(mid_rect.x, mid_rect.y, trail_budget, mid_rect.h),
                    &chrome.trail,
                    font,
                    theme,
                );
                if used > 0.0 {
                    let next_x = mid_rect.x + used + gap;
                    Rect::new(
                        next_x,
                        mid_rect.y,
                        (mid_rect.right() - next_x).max(0.0),
                        mid_rect.h,
                    )
                } else {
                    mid_rect
                }
            } else {
                mid_rect
            };

            if echo_rect.w >= 24.0 {
                if !chrome.status.is_empty() {
                    let status_text =
                        trim_to_width(chrome.status.as_str(), echo_rect.w, font, theme);
                    if !status_text.is_empty() {
                        dl.text(
                            echo_rect,
                            status_text,
                            font,
                            chrome.status_alert,
                            if chrome.status_alert {
                                theme.accent.alert
                            } else {
                                theme.text.secondary
                            },
                            TextAlign::Left,
                        );
                    }
                } else if !show_trail && !chrome.chain.is_empty() {
                    let chain_text = trim_to_width(chrome.chain.as_str(), echo_rect.w, font, theme);
                    if !chain_text.is_empty() {
                        dl.text(
                            echo_rect,
                            chain_text,
                            font,
                            false,
                            theme.text.muted,
                            TextAlign::Left,
                        );
                    }
                }
            }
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
const BASE_DECK_FRAME_HEADER_H: f32 = 26.0;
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

/// One text budget for titles, adjacent actions and trailing badges.
pub(crate) struct DeckHeaderGeometry {
    title: Rect,
    badge: Rect,
    pub actions: Rect,
}

impl DeckHeaderGeometry {
    pub(crate) fn measure(
        hdr: Rect,
        title: &str,
        right_badge: Option<&str>,
        zoomed: bool,
        theme: &Theme,
    ) -> Self {
        let cw = theme.char_width(theme.font.small);
        let title_x = hdr.x + theme.scale_px(9.5);
        let controls = tile_header_controls_reserve(hdr.w, theme.ui_scale(), zoomed);
        let right = (hdr.right() - controls).max(title_x);
        let title_ink = title.chars().count() as f32 * cw;
        let title_min = (title_ink + theme.space.sm).min((right - title_x) * 0.52);
        let separator = theme.scale_px(14.0);
        let badge_budget = (right - title_x - title_min - separator).max(0.);
        let badge_w = right_badge.map_or(0., |label| {
            (label.chars().count() as f32 * cw + theme.scale_px(16.)).min(badge_budget)
        });
        let badge = if badge_w >= theme.scale_px(24.0) {
            Rect::new(right - badge_w - theme.space.gap, hdr.y, badge_w, hdr.h)
        } else {
            Rect::ZERO
        };
        let title_right = if badge.is_empty() {
            right - theme.space.sm
        } else {
            badge.x - theme.space.sm
        };
        let title = Rect::new(title_x, hdr.y, (title_right - title_x).max(0.), hdr.h);
        let action_x = title_x + title_ink.ceil() + theme.space.md;
        let actions = Rect::new(action_x, hdr.y, (title_right - action_x).max(0.), hdr.h)
            .inset(0., theme.space.xs);
        Self {
            title,
            badge,
            actions,
        }
    }
}

/// Draw a deck's outer `CardShell` panel + header strip, returning the inner content `Rect`.
///
/// Focus and mode signaling are applied centrally here so every deck shares identical visual grammar:
/// - Unfocused tiles rest on a neutral `theme.border.hairline` border and `theme.surface.header` strip.
/// - Focused `Normal` tiles highlight with `accent` (`theme.subtle_border(accent)` border + soft header tint).
/// - Focused `Compose` tiles elevate with `theme.accent.edit` (amber) border and stronger header tint.
/// - Focused `Jam` tiles elevate with `theme.accent.jam` (violet/magenta) border and stronger header tint.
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
        let top_emph = if is_jam || is_compose { 0.24 } else { 0.14 };
        let bot_emph = if is_jam || is_compose { 0.10 } else { 0.05 };
        (
            theme.tint_surface(header_accent, top_emph),
            theme.tint_surface(header_accent, bot_emph),
        )
    } else {
        (theme.surface.header, theme.surface.header)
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
        let bar_h = (hdr.h - 8.0).max(8.0);
        dl.rounded(
            Rect::new(hdr.x + 3.0, hdr.y + (hdr.h - bar_h) * 0.5, 2.5, bar_h),
            if focused {
                header_accent
            } else {
                theme.dimmed(accent, theme.opacity.secondary)
            },
            1.25,
        );
        dl.fill(
            Rect::new(hdr.x, hdr.bottom() - 1.0, hdr.w, 1.0),
            divider_col,
        );

        let geometry = DeckHeaderGeometry::measure(hdr, title, right_badge, dl.tile_zoomed, theme);
        let title_max_chars = theme.fit_chars(geometry.title.w, theme.font.small);
        let trimmed_title = crate::display::trim_label(title, title_max_chars);
        if !trimmed_title.is_empty() {
            dl.text(
                geometry.title,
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
        if let Some(badge) = right_badge.filter(|_| !geometry.badge.is_empty()) {
            let limit = theme.fit_chars(geometry.badge.w - theme.space.xs, theme.font.small);
            dl.text(
                geometry.badge,
                crate::display::trim_label(badge, limit),
                theme.font.small,
                false,
                theme.text.muted,
                TextAlign::Right,
            );
            if let Some(hit) = right_badge_hit {
                dl.push_hit_rect(geometry.badge, hit);
            }
        }
    });

    body.inset(6.0, 5.0)
}

/// Width reserved on the right edge of every tile header for the unified
/// `[MAXIMIZED]` (when zoomed) + `[▾] [Follow/Pin] [+] [×]` pills.
#[inline]
pub fn tile_header_controls_reserve(header_w: f32, ui_scale: f32, zoomed: bool) -> f32 {
    let s = crate::metrics::sanitize_ui_scale(ui_scale);
    if header_w < 190.0 * s {
        0.0
    } else if header_w < 280.0 * s {
        (68.0 * s).round()
    } else if zoomed {
        // When maximized, `[×]` is absent (-22px) and `[MAXIMIZED]` (+76px) sits cleanly beside `[▾]`.
        (184.0 * s).round()
    } else {
        (126.0 * s).round()
    }
}

/// Draw the unified BSP tile action pills (`[MAXIMIZED]` when zoomed, `[▾]` Lens switch,
/// `[Pin]`/`[Follow]`, `[+]` Split, `[×]` Close) inside a tile's header strip on `Base` above the
/// tile drag strip.
pub fn draw_tile_header_controls(
    dl: &mut DisplayList,
    tile_rect: Rect,
    tile_id: TileId,
    pinned: bool,
    can_close: bool,
    zoomed: bool,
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
    let font = theme.font.caption;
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
                theme.stroke.hairline,
                theme.glow.none,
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
            theme.stroke.hairline,
            theme.glow.none,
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
                theme.stroke.hairline,
                if pinned {
                    theme.glow.subtle
                } else {
                    theme.glow.none
                },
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
                theme.stroke.hairline,
                theme.glow.none,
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

            if zoomed {
                rx -= gap;
                let max_font = theme.font.micro;
                let max_lbl = "MAXIMIZED";
                let max_w = (max_lbl.chars().count() as f32 * theme.char_width(max_font) + 12.0)
                    .clamp((64.0 * s).round(), (88.0 * s).round());
                rx -= max_w;
                let max_r = Rect::new(rx, btn_y, max_w, btn_h);
                let (mbg, mborder, mfg) = theme.pill_colors(theme.accent.warning_key, true);
                dl.panel(
                    max_r,
                    mbg,
                    mborder,
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.active,
                );
                dl.text(max_r, max_lbl, max_font, true, mfg, TextAlign::Center);
                dl.push_hit_rect(max_r, HitTarget::Chrome(ChromeHit::TileZoomButton(tile_id)));
            }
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
    let border = theme.glow_tint(accent, theme.opacity.strong);
    dl.panel(
        preview_rect,
        fill,
        border,
        theme.radii.panel,
        theme.stroke.accent,
        theme.glow.focus_border,
    );

    let label = zone.label();
    let badge_w = (label.chars().count() as f32 * theme.char_width(theme.font.small)
        + theme.scale_px(22.0))
    .min((preview_rect.w - 16.0).max(0.0));
    let badge_h = theme.scale_px(24.0).min((preview_rect.h - 12.0).max(0.0));
    if badge_w >= 48.0 && badge_h >= 16.0 {
        let badge = Rect::new(
            preview_rect.x + (preview_rect.w - badge_w) * 0.5,
            preview_rect.y + (preview_rect.h - badge_h) * 0.5,
            badge_w,
            badge_h,
        );
        dl.panel(
            badge,
            theme.translucent_overlay(0.94),
            border,
            theme.radii.badge,
            theme.stroke.focus,
            theme.glow.active,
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
                theme.pill_colors(spec.active_accent, true)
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
                if active {
                    theme.stroke.focus
                } else {
                    theme.stroke.hairline
                },
                if active {
                    theme.glow.active
                } else {
                    theme.glow.none
                },
            );
            dl.text(tr, label, font, active, fg, TextAlign::Center);
            if let Some(&hit) = spec.tab_hits.get(idx) {
                dl.push_hit_rect(tr, hit);
            }
            tx += tw + 5.0;
        }

        if let Some((badge_text, badge_accent)) = spec.badge {
            if !badge_text.is_empty() {
                let zfont = theme.font.caption;
                let zcw = theme.char_width(zfont);
                let avail = (bar.right() - tx - 8.0).max(0.0);
                let zw = (badge_text.chars().count() as f32 * zcw + 16.0).min(avail.min(220.0));
                if zw >= 56.0 {
                    tx += 4.0;
                    let zr = Rect::new(tx, pill_y, zw, pill_h);
                    let (zbg, zborder, zfg) = theme.pill_colors(badge_accent, false);
                    dl.panel(
                        zr,
                        zbg,
                        zborder,
                        theme.radii.badge,
                        theme.stroke.hairline,
                        theme.glow.none,
                    );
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
                let hfont = theme.font.caption;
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
            theme.dimmed(theme.border.subtle, theme.opacity.subdued),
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
    fn draw_trail_inline_left_truncates_long_trails_on_one_line_with_balanced_clips() {
        let theme = Theme::cadence_dark();
        let font = theme.font.caption;
        let cw = theme.char_width(font);
        let long_trail: Vec<String> = vec![
            "ARRANGE".into(),
            "PLACEMENT Kick on Kick".into(),
            "PATTERN Kick".into(),
            "PLACEMENT Hats on Hats".into(),
            "PATTERN Hats".into(),
            "PLACEMENT Bass on Bass".into(),
            "PATTERN Bass".into(),
        ];

        // Narrow area drops oldest leading crumbs from the left, prefixes `… › `, retains
        // the rightmost crumbs on one line, and balances push_clip/pop_clip.
        let area = Rect::new(10.0, 40.0, 320.0, 18.0);
        let mut dl = DisplayList::new(640.0, 200.0, 1.0);
        let used = draw_trail_inline(&mut dl, area, &long_trail, font, &theme);
        assert!(used > 0.0 && used <= area.w + 0.01);
        assert_eq!(dl.current_clip(), dl.viewport);
        assert_eq!(dl.base.texts.len(), 1);
        let run = &dl.base.texts[0];
        assert!(
            run.text.starts_with("… › "),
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
            run.text.chars().count() as f32 * cw <= run.rect.w + 0.5,
            "trail text ({:?}) must fit on a single line inside {:.1}px",
            run.text,
            run.rect.w
        );

        // Very narrow area where even the single current crumb overflows trims cleanly with `…`.
        let tight = Rect::new(10.0, 40.0, 120.0, 18.0);
        let mut tight_dl = DisplayList::new(640.0, 200.0, 1.0);
        draw_trail_inline(
            &mut tight_dl,
            tight,
            &["PATTERN Extremely Long Arpeggio Lead".into()],
            font,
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
            tight_run.text.chars().count() as f32 * cw <= tight_run.rect.w + 0.5,
            "trimmed single crumb must fit on one line"
        );

        // Wide area renders the full trail untruncated.
        let wide = Rect::new(10.0, 40.0, 1000.0, 18.0);
        let mut wide_dl = DisplayList::new(1200.0, 200.0, 1.0);
        draw_trail_inline(
            &mut wide_dl,
            wide,
            &["ARRANGE".into(), "PATTERN Kick".into()],
            font,
            &theme,
        );
        assert_eq!(wide_dl.current_clip(), wide_dl.viewport);
        assert_eq!(wide_dl.base.texts[0].text, "ARRANGE › PATTERN Kick");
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

        let mut hdr_dl = DisplayList::new(1024.0, 768.0, 1.0);
        // 2. Narrow 1024px single-row 36px header stays strictly inside bounds without overlap.
        let header_area = Rect::new(0.0, 0.0, 1024.0, 36.0);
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
        assert!(
            hdr_dl.base.texts.iter().any(|r| r.text == "CADENCE"),
            "single-row header should render CADENCE brand mark"
        );
        assert!(
            hdr_dl
                .base
                .texts
                .iter()
                .any(|r| r.text.contains("128.0 BPM")),
            "single-row header should render compact transport readout"
        );
        assert!(
            hdr_dl.base.texts.iter().any(|r| r.text == "Compose"),
            "single-row header should render workspace preset pills on 1024px"
        );

        // 3. Narrow 1024px single-row 24px footer clamps status/project cleanly within bounds.
        let footer_area = Rect::new(0.0, 744.0, 1024.0, 24.0);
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
        let status_run = ftr_dl
            .base
            .texts
            .iter()
            .find(|r| r.align == TextAlign::Left)
            .expect("footer echo text");
        let project_run = ftr_dl
            .base
            .texts
            .iter()
            .find(|r| r.align == TextAlign::Right)
            .expect("footer project text");
        assert!(
            status_run.text.chars().count() as f32 * theme.char_width(theme.font.caption)
                <= status_run.rect.w + 0.5,
            "trimmed footer echo must fit its rect"
        );
        assert!(
            status_run.rect.right() <= project_run.rect.x + 0.5,
            "footer echo ({}) must stay strictly left of project label ({})",
            status_run.rect.right(),
            project_run.rect.x
        );

        // 4. Empty status falls back cleanly to quiet chain echo on the same single line.
        let mut chain_chrome = chrome;
        chain_chrome.status.clear();
        chain_chrome.chain = "Pattern: Motif".into();
        let mut chain_dl = DisplayList::new(1024.0, 768.0, 1.0);
        draw_footer(&mut chain_dl, footer_area, &chain_chrome, &theme);
        assert_eq!(chain_dl.current_clip(), chain_dl.viewport);
        let chain_run = chain_dl
            .base
            .texts
            .iter()
            .find(|r| r.align == TextAlign::Left)
            .expect("chain fallback echo");
        assert_eq!(chain_run.text, "Pattern: Motif");
        let _ = (small_cw, body_cw, title_cw);
    }
}
