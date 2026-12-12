//! A fixed project and audio row above the transport and performance row.
//! Reserve space for health and recording before allocating optional metadata.

use super::{
    trim_to_width, ChromeHit, ChromeView, Color, DisplayList, HitTarget, QuadStyle, Rect,
    TextAlign, Theme,
};
use crate::decks::output::dsp_cpu_color;
use crate::widgets::layout_stack::Dock;
use crate::widgets::studio::{MeterOrientation, StereoMeter};
use cadence_app::layout::DeckKind;
use cadence_app::view::{AudioStreamStatus, CapturePhase, FollowMode};

pub fn draw_header(dl: &mut DisplayList, area: Rect, chrome: &ChromeView, theme: &Theme) {
    if area.is_empty() {
        return;
    }
    let (top, bottom) = area.split_top((area.h * 0.5).round());
    let rule = theme.stroke.hairline;
    let mut draw_row = |rect, paint: fn(&mut DisplayList, &ChromeView, &Theme, Rect)| {
        dl.with_clip(rect, |dl| {
            dl.quad_full(
                rect,
                QuadStyle::gradient(theme.surface.header, theme.surface.recessed),
            );
            dl.fill(
                Rect::new(rect.x, rect.bottom() - rule, rect.w, rule),
                theme.border.hairline,
            );
            let row = rect.inset(theme.scale_px(9.0), theme.scale_px(3.0));
            if !row.is_empty() {
                paint(dl, chrome, theme, row);
            }
        });
    };
    draw_row(top, project_row);
    draw_row(bottom, transport_row);
}

fn text_width(label: &str, font: f32, theme: &Theme) -> f32 {
    (label.chars().count() as f32 * theme.char_width(font)).ceil()
}

fn button(
    dl: &mut DisplayList,
    rect: Rect,
    label: &str,
    accent: Option<Color>,
    target: ChromeHit,
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }
    let (bg, border, fg) = accent.map_or(
        (
            theme.surface.elevated,
            theme.border.hairline,
            theme.text.primary,
        ),
        |c| theme.pill_colors(c, true),
    );
    dl.panel(
        rect,
        bg,
        border,
        theme.radii.badge,
        theme.stroke.hairline,
        theme.glow.none,
    );
    let inner = rect.inset(theme.scale_px(3.), 0.);
    let font = theme.font.caption;
    dl.text(
        inner,
        trim_to_width(label, inner.w, font, theme),
        font,
        true,
        fg,
        TextAlign::Center,
    );
    dl.push_hit_rect(rect, HitTarget::Chrome(target));
}

fn project_row(dl: &mut DisplayList, c: &ChromeView, t: &Theme, area: Rect) {
    let mut row = Dock::new(area);
    let gap = t.scale_px(10.);
    let wide = area.w >= t.scale_px(810.);
    if area.w >= t.scale_px(490.) {
        button(
            dl,
            row.right(area.h.max(t.scale_px(22.))),
            "?",
            None,
            ChromeHit::HelpOpen,
            t,
        );
        row.right(gap);
    }
    if area.w > t.scale_px(265.) {
        let show_bars = c.show_compact_meter && area.w >= t.scale_px(590.);
        let w = t.scale_px(if show_bars { 164. } else { 72. });
        draw_master(dl, row.right(w), c, t, show_bars);
        row.right(gap);
    }
    if area.w > t.scale_px(220.) {
        draw_dsp(
            dl,
            row.right(t.scale_px(if wide { 108. } else { 68. })),
            c,
            t,
        );
        row.right(gap);
        dl.fill(
            row.right(t.stroke.hairline).inset(0., t.scale_px(3.)),
            t.border.subtle,
        );
        row.right(gap);
    }
    if c.audio_health.xrun_count > 0 && row.center().w > t.scale_px(178.) {
        let label = format!("XRUN {}", c.audio_health.xrun_count);
        let w = (text_width(&label, t.font.caption, t) + t.scale_px(10.)).min(t.scale_px(98.));
        button(
            dl,
            row.right(w),
            &label,
            Some(t.accent.warning_key),
            ChromeHit::AudioDevices,
            t,
        );
        row.right(gap);
    }
    if !c.ready && row.center().w > t.scale_px(152.) {
        button(
            dl,
            row.right(t.scale_px(60.)),
            "!ASSETS",
            Some(t.accent.warning_key),
            ChromeHit::FileHubOpen,
            t,
        );
        row.right(gap);
    }
    // Project identity has a stable leading edge even as device details change.
    if wide && row.center().w > t.scale_px(355.) {
        let brand = row.left(text_width("CADENCE", t.font.body, t) + t.scale_px(4.));
        dl.text(
            brand,
            "CADENCE",
            t.font.body,
            true,
            t.accent.focus,
            TextAlign::Left,
        );
        row.left(gap);
        dl.fill(
            row.left(t.stroke.hairline).inset(0., t.scale_px(3.)),
            t.border.subtle,
        );
        row.left(gap);
    }
    let free = row.center().w;
    let title_budget = if free < t.scale_px(106.) {
        free
    } else {
        (free * 0.44).min(t.scale_px(380.))
    };
    let title = row.left(title_budget);
    let mut label = Dock::new(title);
    if c.dirty {
        let dot = label.left(t.scale_px(11.));
        let d = t.scale_px(6.).min(dot.w);
        dl.rounded(
            Rect::new(dot.x, dot.center()[1] - d * 0.5, d, d),
            t.accent.warning_key,
            d * 0.5,
        );
    }
    let title_rect = label.center();
    let font = if wide { t.font.body } else { t.font.small };
    dl.text(
        title_rect,
        trim_to_width(&c.title, title_rect.w, font, t),
        font,
        true,
        t.text.primary,
        TextAlign::Left,
    );
    dl.push_hit_rect(title, HitTarget::Chrome(ChromeHit::FileHubOpen));
    row.left(gap);
    draw_device(dl, row.center(), c, t);
}

fn draw_device(dl: &mut DisplayList, area: Rect, c: &ChromeView, t: &Theme) {
    if area.w < t.scale_px(30.) {
        return;
    }
    let audio = &c.audio_device;
    let health = c.audio_health;
    let label = if health.failed { "!AUDIO" } else { &audio.name };
    let dot = if health.failed {
        t.accent.alert
    } else if health.status == AudioStreamStatus::Silent {
        t.text.muted
    } else {
        t.accent.playhead
    };
    let font = t.font.small;
    let name_min = text_width(label, font, t).min(t.scale_px(98.));
    let lead = t.scale_px(15.);
    let gap = t.scale_px(12.);
    let detail = [audio.details.as_str(), audio.compact.as_str()]
        .into_iter()
        .find(|s| {
            !s.is_empty() && text_width(s, t.font.caption, t) + gap + name_min + lead <= area.w
        });
    let detail_w = detail.map_or(0., |s| text_width(s, t.font.caption, t) + gap);
    let w = (lead + text_width(label, font, t) + detail_w).min(area.w);
    let rect = area.split_right(w).1;
    dl.push_hit_rect(rect, HitTarget::Chrome(ChromeHit::AudioDevices));
    let mut content = Dock::new(rect);
    let light = content.left(lead);
    let d = t.scale_px(5.);
    dl.rounded(
        Rect::new(
            light.center()[0] - d * 0.5,
            light.center()[1] - d * 0.5,
            d,
            d,
        ),
        dot,
        d * 0.5,
    );
    if let Some(s) = detail {
        let specs = content.right(detail_w);
        dl.text(
            specs,
            s,
            t.font.caption,
            false,
            t.text.secondary,
            TextAlign::Right,
        );
    }
    let name = content.center();
    dl.text(
        name,
        trim_to_width(label, name.w, font, t),
        font,
        true,
        if health.failed { dot } else { t.text.primary },
        TextAlign::Left,
    );
}

fn draw_dsp(dl: &mut DisplayList, rect: Rect, c: &ChromeView, t: &Theme) {
    let health = c.audio_health;
    let live =
        health.status != AudioStreamStatus::Silent || health.cpu_load > 0. || health.overloaded;
    let color = if live {
        dsp_cpu_color(health.cpu_load, health.overloaded, t)
    } else {
        t.text.muted
    };
    let label = if live {
        format!("DSP {:>3.0}%", (health.cpu_load * 100.).clamp(0., 999.))
    } else {
        "DSP  --%".into()
    };
    let mut row = Dock::new(rect);
    let width = text_width("DSP 100%", t.font.caption, t) + t.scale_px(2.);
    let text = row.left(width);
    dl.text(
        text,
        trim_to_width(&label, text.w, t.font.caption, t),
        t.font.caption,
        true,
        if health.overloaded || health.cpu_load >= 0.7 {
            color
        } else {
            t.text.primary
        },
        TextAlign::Left,
    );
    row.left(t.scale_px(5.));
    let meter = row.center();
    if meter.w >= t.scale_px(16.) {
        let h = t.scale_px(5.);
        let track = Rect::new(meter.x, meter.center()[1] - h * 0.5, meter.w, h);
        dl.rounded(track, t.border.subtle, h * 0.5);
        if live {
            let filled = track.w * health.cpu_load.clamp(0., 1.);
            if filled > 0. {
                dl.rounded(track.split_left(filled).0, color, h * 0.5);
            }
            let tick = t.scale_px(1.5);
            let x = track.x + (track.w - tick) * health.peak_cpu_load.clamp(0., 1.);
            dl.fill(
                Rect::new(x, track.y - tick, tick, track.h + 2. * tick),
                color,
            );
        }
    }
    dl.push_hit_rect(rect, HitTarget::Chrome(ChromeHit::AudioDevices));
}

fn draw_master(dl: &mut DisplayList, rect: Rect, c: &ChromeView, t: &Theme, bars: bool) {
    let color = if c.master_clipped {
        t.meter.clip
    } else if c.master_hot {
        t.meter.hot
    } else {
        t.text.primary
    };
    let mut row = Dock::new(rect);
    if bars {
        let area = row.left(t.scale_px(87.)).inset(0., t.scale_px(4.));
        StereoMeter::from_norms(c.master_meter)
            .hot(c.master_hot)
            .clipped(c.master_clipped)
            .is_master(true)
            .observed(c.output_observed)
            .orientation(MeterOrientation::Horizontal)
            .channel_gap(t.scale_px(1.5))
            .show_graticules(false)
            .draw(dl, area, t);
        row.left(t.scale_px(4.));
    }
    let r = row.center();
    if c.master_clipped {
        button(dl, r, "CLIP", Some(t.meter.clip), ChromeHit::ClipClear, t);
    } else {
        dl.text(
            r,
            trim_to_width(&c.master_peak_db, r.w, t.font.small, t),
            t.font.small,
            true,
            color,
            TextAlign::Right,
        );
    }
    dl.push_hit_rect(rect, HitTarget::Chrome(ChromeHit::ClipClear));
}

fn transport_row(dl: &mut DisplayList, c: &ChromeView, t: &Theme, area: Rect) {
    let mut row = Dock::new(area);
    let gap = t.scale_px(5.);
    let font = t.font.small;
    let compact = area.w < t.scale_px(750.);
    let transport = format!(
        "{:03}.{}.{}  ·  {:.1} BPM  ·  {}",
        c.bar, c.beat, c.substep, c.bpm, c.time_signature
    );
    let transport_w = text_width(&transport, font, t) + t.scale_px(16.);
    let active = usize::from(c.recording_badge.is_some())
        + usize::from(c.take_armed)
        + usize::from(c.midi_recording)
        + usize::from(c.audition_badge.is_some());
    let play = row.left(t.scale_px(32.));
    button(
        dl,
        play,
        if c.playing { "▶" } else { "■" },
        c.playing.then_some(t.accent.playhead),
        ChromeHit::PlayToggle,
        t,
    );
    row.left(gap);
    let reserve = active as f32 * t.scale_px(53.);
    for (label, w, accent, hit) in [
        ("+ Tile", t.scale_px(54.), None, ChromeHit::AddTile),
        (
            match c.follow_mode {
                FollowMode::Off => "Follow",
                FollowMode::Active => "● Follow",
                FollowMode::Suspended => "○ Follow",
            },
            t.scale_px(69.),
            match c.follow_mode {
                FollowMode::Off => None,
                FollowMode::Active => Some(t.accent.playhead),
                FollowMode::Suspended => Some(t.accent.warning_key),
            },
            ChromeHit::FollowToggle,
        ),
    ] {
        if row.center().w >= transport_w + w + gap + reserve {
            button(dl, row.right(w), label, accent, hit, t);
            row.right(gap);
        }
    }

    let w = transport_w.min((row.center().w - reserve).max(t.scale_px(82.)));
    let main = row.left(w);
    let clock_label = if main.w >= transport_w {
        transport
    } else {
        format!("{:03}.{}.{} · {:.1} BPM", c.bar, c.beat, c.substep, c.bpm)
    };
    dl.panel(
        main,
        t.surface.recessed,
        t.border.hairline,
        t.radii.badge,
        t.stroke.hairline,
        t.glow.none,
    );
    let clock = main.inset(t.scale_px(6.), 0.);
    dl.text(
        clock,
        trim_to_width(&clock_label, clock.w, font, t),
        font,
        true,
        t.text.primary,
        TextAlign::Center,
    );
    dl.push_hit_rect(main, HitTarget::Chrome(ChromeHit::SongPropsOpen));
    row.left(gap);

    // Capture indicators have a minimum width each. A long sample name or
    // audition description can never consume the budget of another recorder.
    let mut count = active;
    let mut indicator = |full: &str, short: &str, color: Color, hit: ChromeHit| {
        let limit = (row.center().w / count as f32 - gap).min(t.scale_px(140.));
        count -= 1;
        if limit < t.scale_px(12.) {
            return;
        }
        let pad = t.scale_px(12.);
        let label = if text_width(full, t.font.caption, t) + pad <= limit {
            full
        } else {
            short
        };
        let w = (text_width(label, t.font.caption, t) + pad).min(limit);
        button(dl, row.left(w), label, Some(color), hit, t);
        row.left(gap);
    };
    if let Some(label) = &c.recording_badge {
        indicator(
            label,
            "REC",
            match c.recording_phase {
                CapturePhase::Recording => t.accent.alert,
                CapturePhase::Armed => t.accent.warning_key,
                _ => t.accent.routing,
            },
            ChromeHit::RecordBadge(DeckKind::Sample),
        );
    }
    if c.take_armed {
        let label = match c.take_recording {
            Some(n) => format!("{} {n}", if c.take_capped { "CAP" } else { "TAKE" }),
            None => "TAKE ARM".into(),
        };
        indicator(
            &label,
            "TAKE",
            if c.playing {
                t.accent.alert
            } else {
                t.accent.warning_key
            },
            ChromeHit::RecordBadge(DeckKind::Take),
        );
    }
    if c.midi_recording {
        indicator(
            "MIDI REC",
            "MIDI",
            t.accent.alert,
            ChromeHit::RecordBadge(DeckKind::Midi),
        );
    }
    if let Some(label) = &c.audition_badge {
        indicator(label, "AUD", t.accent.audition, ChromeHit::AuditionBadge);
    }
    let mut badge = |label: &str, col: Color, hit: ChromeHit| {
        let w = text_width(label, t.font.caption, t) + t.scale_px(13.);
        if row.center().w >= w {
            button(dl, row.left(w), label, Some(col), hit, t);
            row.left(gap);
        }
    };
    if c.midi_learning {
        badge(
            "LEARN",
            t.accent.warning_key,
            ChromeHit::RecordBadge(DeckKind::Midi),
        );
    }
    if c.input_monitoring || c.input_clipped {
        badge(
            if c.input_clipped { "IN CLIP" } else { "MON" },
            if c.input_clipped {
                t.meter.clip
            } else {
                t.accent.routing
            },
            ChromeHit::AudioDevices,
        );
    }
    if c.active_macro_count > 0 {
        let label = if compact {
            format!("M×{}", c.active_macro_count)
        } else {
            format!("Macros {}", c.active_macro_count)
        };
        let w = text_width(&label, t.font.caption, t) + t.scale_px(13.);
        if row.center().w >= w {
            button(
                dl,
                row.right(w),
                &label,
                Some(if c.active_macro_automated > 0 {
                    t.accent.modulation
                } else {
                    t.accent.focus
                }),
                ChromeHit::MacroBadge,
                t,
            );
            row.right(gap);
        }
    }

    let mut info = |label: &str, color: Color, strong: bool| {
        let w = text_width(label, t.font.caption, t);
        if label.is_empty() || w > row.center().w - gap * 3. {
            return;
        }
        let divider = row.left(gap);
        dl.fill(
            Rect::new(
                divider.center()[0],
                area.y + area.h * 0.26,
                t.stroke.hairline,
                area.h * 0.48,
            ),
            t.border.subtle,
        );
        row.left(gap);
        dl.text(
            row.left(w),
            label,
            t.font.caption,
            strong,
            color,
            TextAlign::Left,
        );
        row.left(gap);
    };
    if let Some(n) = c.staged_count {
        info(&format!("STAGED {n}"), t.accent.modulation, true);
    }
    if c.pending_count > 0 {
        info(
            &format!("Queued {}", c.pending_count),
            t.accent.warning_key,
            true,
        );
    }
    if c.live_values + c.override_count > 0 {
        info(
            &format!("Live {}", c.live_values + c.override_count),
            t.accent.playhead,
            true,
        );
    }
    if c.from_here {
        info("From here", t.accent.warning_key, true);
    }
    info(
        &format!("{} {}", c.root_note, c.scale_name),
        t.text.primary,
        true,
    );
    if let Some(section) = &c.section_name {
        info(section, t.accent.playhead, true);
    }
    info(&c.loop_label, t.text.primary, false);
    info(
        &format!("Launch {}", c.live_timing_label),
        t.text.secondary,
        false,
    );
    if let Some(label) = c.end_rule_label {
        info(label, t.text.secondary, false);
    }
    if let Some(ctx) = &c.song_context {
        info(ctx, t.text.secondary, false);
    }
    if let Some(port) = &c.midi_port {
        info(&format!("MIDI · {port}"), t.text.secondary, false);
    }
}
