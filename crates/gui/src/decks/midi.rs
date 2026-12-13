//! Unified GPU Devices Deck (`Audio | MIDI` tabs):
//! - Top `Audio | MIDI` mode tab bar matching the Rack tab bar style 1:1.
//! - `Audio` tab: Navigable `AUDIO INTERFACE` + `ENGINE & RECOVERY` inspector (60%) alongside
//!   live `ENGINE HEALTH` telemetry card (40%: status pill, CPU meter + peak tick, xruns, active
//!   stream summary, and wrapped diagnostic/recovery guidance).
//! - `MIDI` tab: 8 RGB performance pad tiles + 8 Focused/Project Smart Macros, unified
//!   `DEVICE & PROFILE` + `MAPPINGS` inspector (with MIDI OUT error alert), and `LIVE MIDI MONITOR`.
use crate::chrome::{
    deck_tab_bar_height, draw_deck_frame, draw_deck_tab_bar, DeckFrameSpec, DeckTabBarSpec,
};
use crate::decks::output::dsp_cpu_color;
use crate::display::{
    count_wrapped_mono_lines, trim_label, DisplayList, QuadStyle, Rect, TextAlign,
};
use crate::hit::{DevicesHit, HitTarget};
use crate::overlays::wrap_text_bounded;
use crate::theme::{Color, Theme};
use crate::widgets::layout_stack::CardShell;
use crate::widgets::primitives::draw_glass_top_sheen;
use crate::widgets::studio::{MeterOrientation, StereoMeter};
use cadence_app::view::{
    AudioActionTone, AudioDeckRowView, AudioDeckView, AudioInputStatus, AudioInputView,
    AudioInspectorGroup, AudioStreamStatus, CapturePhase, DevicesTab, MidiDeckView,
    MidiDeviceRowKind, MidiDeviceRowView, MidiMappingRowView, UiModeKind,
};

const DEVICES_MIN_W: f32 = 160.0;
const DEVICES_MIN_H: f32 = 90.0;

/// Single source of truth for the Devices deck (`Audio | MIDI`) layout inside `with_lens_geometry`.
#[derive(Clone, Copy, Debug)]
struct DevicesDeckGeometry {
    tab_bar: Rect,
    content: Option<Rect>,
}

#[derive(Clone, Copy, Debug)]
struct MidiTabGeometry {
    banner: Option<Rect>,
    upper_vis: Option<(Rect, Rect)>,
    lower: Option<(Rect, Option<Rect>)>,
}

impl DevicesDeckGeometry {
    fn measure(inner: Rect, theme: &Theme) -> Option<Self> {
        if inner.w < DEVICES_MIN_W || inner.h < DEVICES_MIN_H {
            return None;
        }
        let (tab_bar, rest) = inner.split_top(deck_tab_bar_height(theme));
        let raw_content = Rect::new(rest.x, rest.y + 4.0, rest.w, (rest.h - 4.0).max(0.0));
        let content = (raw_content.h >= 40.0).then_some(raw_content);
        Some(Self { tab_bar, content })
    }

    fn audio_columns(area: Rect) -> (Rect, Option<Rect>) {
        let gap = 10.0;
        let inspector_w = if area.w >= 460.0 {
            (area.w * 0.60).clamp(280.0, (area.w - 200.0).max(280.0))
        } else {
            area.w
        };
        let inspector = Rect::new(area.x, area.y, inspector_w.min(area.w), area.h);
        let health_x = inspector.right() + gap;
        let health_w = (area.right() - health_x).max(0.0);
        let health = (health_w >= 180.0).then(|| Rect::new(health_x, area.y, health_w, area.h));
        (inspector, health)
    }

    fn midi_sections(area: Rect, has_banner: bool) -> MidiTabGeometry {
        let (banner, rest) = if has_banner {
            let (b, lower) = area.split_top(28.0);
            (
                Some(b),
                Rect::new(lower.x, lower.y + 6.0, lower.w, (lower.h - 6.0).max(0.0)),
            )
        } else {
            (None, area)
        };
        if rest.h < 40.0 {
            return MidiTabGeometry {
                banner,
                upper_vis: None,
                lower: None,
            };
        }
        let (upper_vis, body) = if rest.h >= 270.0 {
            let vis_h = (rest.h * 0.30).clamp(112.0, 146.0);
            let (vis_row, lower) = rest.split_top(vis_h);
            let gap = 10.0;
            let left_w = (vis_row.w * 0.46).max(200.0);
            let pads = Rect::new(vis_row.x, vis_row.y, left_w, vis_row.h);
            let macros = Rect::new(
                pads.right() + gap,
                vis_row.y,
                (vis_row.w - left_w - gap).max(0.0),
                vis_row.h,
            );
            (
                Some((pads, macros)),
                Rect::new(lower.x, lower.y + 8.0, lower.w, (lower.h - 8.0).max(0.0)),
            )
        } else {
            (None, rest)
        };
        let lower = if body.h >= 40.0 {
            let gap = 10.0;
            let inspector_w = (body.w * 0.66).max(260.0).min(body.w);
            let inspector = Rect::new(body.x, body.y, inspector_w, body.h);
            let log_w = (body.w - inspector_w - gap).max(0.0);
            let log =
                (log_w >= 140.0).then(|| Rect::new(inspector.right() + gap, body.y, log_w, body.h));
            Some((inspector, log))
        } else {
            None
        };
        MidiTabGeometry {
            banner,
            upper_vis,
            lower,
        }
    }
}

/// Shared glass inspector shell split (scrollable list body + footer counter + scrollbar gutter).
#[derive(Clone, Copy, Debug)]
struct InspectorShellGeometry {
    body: Rect,
    footer: Rect,
}

impl InspectorShellGeometry {
    fn open(dl: &mut DisplayList, area: Rect, theme: &Theme) -> Self {
        let inner = glass_panel_shell(theme.radii.panel, 8.0, 6.0).draw(dl, area, theme);
        Self::measure(inner)
    }

    fn measure(inner: Rect) -> Self {
        let (body, footer) = inner.split_bottom(18.0);
        let body = Rect::new(body.x, body.y, body.w, (body.h - 4.0).max(0.0));
        Self { body, footer }
    }

    fn scroll_metrics(self, content_h: f32) -> (f32, f32, f32) {
        let max_scroll = (content_h - self.body.h).max(0.0);
        let scrollbar_w = if max_scroll > 0.5 { 6.0 } else { 0.0 };
        let content_w =
            (self.body.w - scrollbar_w - if scrollbar_w > 0.0 { 4.0 } else { 0.0 }).max(80.0);
        (max_scroll, scrollbar_w, content_w)
    }
}

/// Shared 4×2 tile grid used by both the Performance Pads and Smart Macros panels.
#[derive(Clone, Copy, Debug)]
struct Grid4x2Geometry {
    header: Rect,
    grid: Rect,
    gap: f32,
    tile_w: f32,
    tile_h: f32,
}

impl Grid4x2Geometry {
    const COLS: usize = 4;
    const ROWS: usize = 2;
    const GAP: f32 = 6.0;

    fn measure(inner: Rect) -> Self {
        let (header, grid) = inner.split_top(18.0);
        let tile_w = ((grid.w - Self::GAP * (Self::COLS - 1) as f32) / Self::COLS as f32).max(20.0);
        let tile_h = ((grid.h - Self::GAP * (Self::ROWS - 1) as f32) / Self::ROWS as f32).max(20.0);
        Self {
            header,
            grid,
            gap: Self::GAP,
            tile_w,
            tile_h,
        }
    }

    fn cell(self, idx: usize) -> Rect {
        let col = idx % Self::COLS;
        let row = idx / Self::COLS;
        Rect::new(
            self.grid.x + col as f32 * (self.tile_w + self.gap),
            self.grid.y + row as f32 * (self.tile_h + self.gap),
            self.tile_w,
            self.tile_h,
        )
    }
}

struct AlertBoxSpec<'a> {
    heading: Option<&'a str>,
    body: &'a str,
    footer: Option<&'a str>,
    footer_bold: bool,
    max_lines: usize,
    line_h: f32,
    pad_x: f32,
    pad_y: f32,
    min_h: f32,
    min_chars: usize,
    accent: Option<Color>,
    glow: f32,
}

/// Shared wrapped diagnostic/alert/note box layout used across Audio Engine Health and MIDI Monitor.
#[derive(Clone, Debug)]
struct AlertBoxGeometry {
    outer: Rect,
    inner: Rect,
    max_chars: usize,
    wrapped: Vec<String>,
    line_h: f32,
    heading_h: f32,
    footer_h: f32,
}

impl AlertBoxGeometry {
    fn measure(area: Rect, spec: &AlertBoxSpec<'_>, theme: &Theme) -> Option<Self> {
        if area.h < spec.min_h {
            return None;
        }
        let font = theme.font.caption;
        let text_w = (area.w - spec.pad_x * 2.0).max(80.0);
        let max_chars = (text_w / theme.char_width(font))
            .floor()
            .max(spec.min_chars as f32) as usize;
        let wrapped = wrap_text_bounded(spec.body, max_chars, spec.max_lines);
        let heading_h = if spec.heading.is_some() {
            spec.line_h + 2.0
        } else {
            0.0
        };
        let footer_h = if spec.footer.is_some() {
            spec.line_h + 4.0
        } else {
            0.0
        };
        let ideal_h =
            spec.pad_y * 2.0 + 2.0 + heading_h + wrapped.len() as f32 * spec.line_h + footer_h;
        let outer = Rect::new(area.x, area.y, area.w, ideal_h.min(area.h).max(spec.min_h));
        let inner = outer.inset(spec.pad_x, spec.pad_y);
        Some(Self {
            outer,
            inner,
            max_chars,
            wrapped,
            line_h: spec.line_h,
            heading_h,
            footer_h,
        })
    }

    fn draw(&self, dl: &mut DisplayList, spec: &AlertBoxSpec<'_>, theme: &Theme) {
        let font = theme.font.caption;
        if let Some(accent) = spec.accent {
            dl.panel(
                self.outer,
                theme.tint_surface(accent, 0.48),
                theme.focus_ring(accent),
                theme.radii.badge,
                theme.stroke.hairline,
                spec.glow,
            );
        } else {
            dl.panel(
                self.outer,
                theme.dimmed(theme.surface.elevated, theme.opacity.secondary),
                theme.border.hairline,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.none,
            );
        }
        let mut ly = self.inner.y;
        if let (Some(heading), Some(accent)) = (spec.heading, spec.accent) {
            dl.text(
                Rect::new(self.inner.x, ly, self.inner.w, self.heading_h - 1.0),
                heading,
                font,
                true,
                accent,
                TextAlign::Left,
            );
            ly += self.heading_h;
        }
        let body_limit = self.inner.bottom() - self.footer_h + 2.0;
        let body_col = if spec.accent.is_some() {
            theme.text.primary
        } else {
            theme.text.muted
        };
        for line in &self.wrapped {
            if ly + self.line_h - 1.0 > body_limit {
                break;
            }
            dl.text(
                Rect::new(self.inner.x, ly, self.inner.w, self.line_h),
                line,
                font,
                false,
                body_col,
                TextAlign::Left,
            );
            ly += self.line_h;
        }
        if let (Some(footer), Some(accent)) = (spec.footer, spec.accent) {
            let tip_y = (ly + 2.0).min(self.inner.bottom() - self.line_h);
            if tip_y >= self.inner.y + self.heading_h - 1.0 {
                dl.text(
                    Rect::new(self.inner.x, tip_y, self.inner.w, self.line_h),
                    trim_label(footer, self.max_chars),
                    font,
                    spec.footer_bold,
                    accent,
                    TextAlign::Left,
                );
            }
        }
    }
}

fn glass_panel_shell(radius: f32, pad_x: f32, pad_y: f32) -> CardShell {
    let mut shell = CardShell::stage_glass(radius, pad_x, pad_y);
    shell.shadow_offset_y = 2.0;
    shell.shadow_expand = 0.5;
    shell.shadow_alpha = 0.16;
    shell.sheen_inset_x = (radius + 4.0).max(8.0);
    shell
}

pub fn draw_midi_with_scroll(
    dl: &mut DisplayList,
    area: Rect,
    view: &MidiDeckView,
    scroll_offset: Option<usize>,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    let (title, subtitle, accent) = match view.active_tab {
        DevicesTab::Audio => {
            let sub = match &view.audio.active_output {
                Some(dev) => format!("{dev}  ·  {}", view.audio.status.label()),
                None => view.audio.status.label().to_owned(),
            };
            let accent = if view.audio.failed {
                theme.accent.alert
            } else if view.audio.overloaded {
                theme.accent.warning_key
            } else {
                theme.accent.focus
            };
            ("DEVICES  ·  AUDIO", sub, accent)
        }
        DevicesTab::Midi => {
            let mut sub = if view.custom_profile_path.is_some() {
                format!("{} [CUSTOM]  ·  {}", view.profile_name, view.feedback_label)
            } else {
                format!("{}  ·  {}", view.profile_name, view.feedback_label)
            };
            if view.midi_out_error.is_some() {
                sub.push_str("  ·  !OUT ERR");
            }
            ("DEVICES  ·  MIDI", sub, theme.accent.modulation)
        }
    };
    let inner = draw_deck_frame(
        dl,
        area,
        &DeckFrameSpec {
            title,
            right_badge: Some(&subtitle),
            accent,
            focused,
            mode,
        },
        theme,
    );
    dl.with_lens_geometry(inner, theme, |dl, inner, theme| {
        let Some(geom) = DevicesDeckGeometry::measure(inner, theme) else {
            return;
        };
        // Top mode tab bar (`Audio | MIDI`) matching Rack's `Panel | Patchbay | Zones` 1:1.
        draw_devices_mode_bar(dl, geom.tab_bar, view, accent, theme);

        if let Some(content) = geom.content {
            match view.active_tab {
                DevicesTab::Audio => draw_audio_tab(dl, content, &view.audio, scroll_offset, theme),
                DevicesTab::Midi => draw_midi_tab(dl, content, view, scroll_offset, theme),
            }
        }
    });
}

fn draw_devices_mode_bar(
    dl: &mut DisplayList,
    bar: Rect,
    view: &MidiDeckView,
    active_accent: Color,
    theme: &Theme,
) {
    let tab_labels: [(&'static str, bool); 2] = view.tabs.map(|(_, label, active)| (label, active));
    let tab_hits: Vec<HitTarget> = view
        .tabs
        .iter()
        .map(|&(tab, _, _)| HitTarget::Devices(DevicesHit::Tab(tab)))
        .collect();
    draw_deck_tab_bar(
        dl,
        bar,
        &DeckTabBarSpec {
            tabs: &tab_labels,
            tab_hits: &tab_hits,
            active_accent,
            badge: None,
            right_hint: None,
        },
        theme,
    );
}

fn draw_audio_tab(
    dl: &mut DisplayList,
    area: Rect,
    audio: &AudioDeckView,
    scroll_offset: Option<usize>,
    theme: &Theme,
) {
    let (inspector_rect, health_rect) = DevicesDeckGeometry::audio_columns(area);
    draw_audio_inspector_panel(dl, inspector_rect, audio, scroll_offset, theme);
    if let Some(health_rect) = health_rect {
        draw_engine_health_panel(dl, health_rect, audio, theme);
    }
}

/// Shared responsive columns for device settings. Reserve the scrollbar gutter
/// while measuring so adding a row cannot change the wrap width of every row.
#[derive(Clone, Copy)]
struct DeviceRowGeometry {
    label_w: f32,
    value_w: f32,
    stacked: bool,
    row_h: f32,
}

impl DeviceRowGeometry {
    fn measure<'a>(
        area: Rect,
        label_width: f32,
        details: impl Iterator<Item = &'a str>,
        theme: &Theme,
    ) -> Self {
        let width = (area.w - 10.0).max(0.0);
        let stacked = width < 460.0;
        let label_w = label_width.min(width * 0.42);
        let value_w = (width - label_w - 16.0).max(0.0);
        let value_w = if stacked {
            value_w
        } else {
            value_w.min(240.).min(width * 0.38)
        };
        let detail_w = if stacked {
            width - 16.
        } else {
            width - label_w - value_w - 24.
        };
        let chars = theme.fit_chars(detail_w, theme.font.micro).max(1);
        let lines = details
            .map(|s| count_wrapped_mono_lines(s, chars, usize::MAX))
            .max()
            .unwrap_or_default();
        let detail_h = lines as f32 * theme.line_height(theme.font.micro);
        let row_h = if stacked {
            theme.space.row_h + detail_h + theme.space.xs
        } else {
            theme.space.row_h.max(detail_h + theme.space.sm)
        };
        Self {
            label_w,
            value_w,
            stacked,
            row_h,
        }
    }

    fn cells(self, row: Rect, theme: &Theme) -> (Rect, Rect, Rect) {
        let content = row.inset(theme.space.sm, 0.);
        let (top, below) = if self.stacked {
            content.split_top(theme.space.row_h)
        } else {
            (content, Rect::ZERO)
        };
        let (label, rest) = top.split_left(self.label_w);
        let (value, right) = rest.split_left(self.value_w);
        let detail = if self.stacked {
            below.split_bottom(theme.space.xs).0
        } else {
            right.split_left(theme.space.sm).1
        };
        let pill = value.inset(0., ((value.h - theme.space.pill_h) * 0.5).max(0.));
        (label, pill, detail)
    }
}

fn draw_audio_inspector_panel(
    dl: &mut DisplayList,
    area: Rect,
    audio: &AudioDeckView,
    scroll_offset: Option<usize>,
    theme: &Theme,
) {
    use crate::widgets::{
        draw_vertical_scrollbar, layout_grouped_rows_custom_with_scroll, GroupedListItem,
    };

    let shell = InspectorShellGeometry::open(dl, area, theme);
    let body = shell.body;
    let footer = shell.footer;

    let geometry = DeviceRowGeometry::measure(
        body,
        114.,
        audio.rows.iter().map(|row| row.detail.as_str()),
        theme,
    );
    let layout = layout_grouped_rows_custom_with_scroll(
        &audio.rows,
        0.0,
        body.h,
        18.0,
        3.0,
        geometry.row_h,
        3.0,
        8.0,
        scroll_offset,
        |row| row.group_kind,
        |row| row.selected,
    );
    let (max_scroll, scrollbar_w, content_w) = shell.scroll_metrics(layout.content_h);

    dl.with_clip(body, |dl| {
        for (iy, ih, item) in layout.items {
            let y = body.y + iy - layout.scroll_y;
            if y + ih < body.y - 2.0 || y > body.bottom() + 2.0 {
                continue;
            }
            let r = Rect::new(body.x, y, content_w, ih);
            match item {
                GroupedListItem::Header(group_kind) => {
                    let accent = match group_kind {
                        AudioInspectorGroup::Interface => theme.accent.focus,
                        AudioInspectorGroup::InputRecording => theme.accent.playhead,
                        AudioInspectorGroup::EngineRecovery => theme.accent.warning_key,
                    };
                    dl.text(
                        Rect::new(r.x + 2.0, r.y, r.w - 4.0, r.h),
                        group_kind.title(),
                        theme.font.caption,
                        true,
                        accent,
                        TextAlign::Left,
                    );
                }
                GroupedListItem::Row(row_idx, row) => {
                    draw_audio_row(dl, r, row, geometry, theme);
                    dl.push_hit_rect(r, HitTarget::Devices(DevicesHit::Row(row_idx)));
                }
            }
        }

        draw_vertical_scrollbar(
            dl,
            body,
            scrollbar_w,
            layout.content_h,
            layout.scroll_y,
            max_scroll,
            theme,
        );
    });

    let pos_text = format!("{}/{}", audio.cursor + 1, audio.rows.len().max(1));
    dl.text(
        footer,
        pos_text,
        theme.font.caption,
        false,
        theme.text.muted,
        TextAlign::Right,
    );
}

fn draw_audio_row(
    dl: &mut DisplayList,
    r: Rect,
    row: &AudioDeckRowView,
    geometry: DeviceRowGeometry,
    theme: &Theme,
) {
    if row.active_edit {
        let (row_bg, _, _) = theme.row_colors(true, true);
        dl.panel(
            r,
            row_bg,
            theme.focus_ring(theme.accent.edit),
            theme.radii.badge,
            theme.stroke.focus,
            theme.glow.edit_border * 0.45,
        );
    } else {
        dl.panel(
            r,
            theme.dimmed(theme.surface.elevated, theme.opacity.subdued),
            theme.border.hairline,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.none,
        );
    }

    let (label, val_pill, detail) = geometry.cells(r, theme);
    dl.text(
        label,
        trim_label(row.label, theme.fit_chars(label.w, theme.font.small)),
        theme.font.small,
        true,
        if row.active_edit {
            theme.accent.edit
        } else {
            theme.text.secondary
        },
        TextAlign::Left,
    );

    let (pill_bg, pill_border, pill_text, pill_glow) = if row.actionable {
        let action_accent = match row.action_tone {
            AudioActionTone::Alert => theme.accent.alert,
            AudioActionTone::Warning => {
                if row.active {
                    theme.accent.alert
                } else {
                    theme.accent.warning_key
                }
            }
            AudioActionTone::Routing => theme.accent.routing,
        };
        if row.active {
            let (bg, _, fg) = theme.pill_colors(action_accent, false);
            (bg, theme.focus_ring(action_accent), fg, 0.08)
        } else {
            (
                theme.tint_surface(action_accent, 0.32),
                theme.border.hairline,
                theme.text.primary,
                0.0,
            )
        }
    } else if row.active_edit {
        let (bg, _, fg) = theme.pill_colors(theme.accent.edit, true);
        (bg, theme.focus_ring(theme.accent.edit), fg, 0.16)
    } else if row.active {
        (
            theme.tint_surface(theme.accent.playhead, 0.35),
            theme.subtle_border(theme.accent.playhead),
            theme.text.primary,
            0.0,
        )
    } else {
        (
            theme.surface.recessed,
            theme.border.subtle,
            theme.text.secondary,
            0.0,
        )
    };

    dl.panel(
        val_pill,
        pill_bg,
        pill_border,
        theme.radii.badge,
        theme.stroke.hairline,
        pill_glow,
    );
    let val_cw = theme.char_width(theme.font.caption);
    dl.text(
        val_pill.inset(6.0, 0.0),
        trim_label(&row.value, ((val_pill.w - 12.0) / val_cw).max(6.0) as usize),
        theme.font.caption,
        row.active_edit || row.active || row.actionable,
        pill_text,
        if row.actionable {
            TextAlign::Center
        } else {
            TextAlign::Left
        },
    );

    dl.text(
        detail,
        row.detail.as_str(),
        theme.font.micro,
        false,
        theme.text.secondary,
        TextAlign::Left,
    );
}

fn draw_engine_health_panel(
    dl: &mut DisplayList,
    area: Rect,
    audio: &AudioDeckView,
    theme: &Theme,
) {
    let (status_accent, panel_border, panel_glow) = match audio.status {
        AudioStreamStatus::Running => (theme.accent.playhead, None, 0.0),
        AudioStreamStatus::Silent => (theme.text.muted, None, 0.0),
        AudioStreamStatus::Overloaded => (
            theme.accent.warning_key,
            Some(theme.subtle_border(theme.accent.warning_key)),
            0.14,
        ),
        AudioStreamStatus::Failed => (
            theme.accent.alert,
            Some(theme.focus_ring(theme.accent.alert)),
            0.18,
        ),
    };
    let mut shell = glass_panel_shell(theme.radii.panel, 10.0, 8.0);
    if let Some(bdr) = panel_border {
        shell = shell.with_border(bdr);
    }
    let inner = shell.draw(dl, area, theme);
    if panel_glow > 0.0 {
        if let Some(bdr) = panel_border {
            dl.panel(
                area,
                Color::TRANSPARENT,
                bdr,
                theme.radii.panel,
                theme.stroke.focus,
                panel_glow,
            );
        }
    }
    if inner.w < 100.0 || inner.h < 60.0 {
        return;
    }
    dl.with_clip(inner, |dl| {
        // 1. Header row: ENGINE HEALTH + semantic status badge pill.
        let (hdr, rest) = inner.split_top(22.0);
        let badge_label = audio.status.label();
        let bfont = theme.font.caption;
        let bw = (badge_label.chars().count() as f32 * theme.char_width(bfont) + 16.0)
            .clamp(64.0, (hdr.w * 0.58).max(64.0));
        let badge_rect = Rect::new(hdr.right() - bw, hdr.y + 1.0, bw, hdr.h - 2.0);
        dl.text(
            Rect::new(hdr.x, hdr.y, (hdr.w - bw - 8.0).max(0.0), hdr.h),
            "ENGINE HEALTH",
            theme.font.caption,
            true,
            theme.accent.focus,
            TextAlign::Left,
        );
        let (sbg, _, sfg) = theme.pill_colors(status_accent, false);
        dl.panel(
            badge_rect,
            sbg,
            theme.focus_ring(status_accent),
            theme.radii.badge,
            theme.stroke.hairline,
            if matches!(
                audio.status,
                AudioStreamStatus::Overloaded | AudioStreamStatus::Failed
            ) {
                theme.glow.active
            } else {
                theme.glow.subtle
            },
        );
        dl.text(
            badge_rect.inset(4.0, 0.0),
            trim_label(
                badge_label,
                ((badge_rect.w - 8.0) / theme.char_width(bfont)).max(6.0) as usize,
            ),
            bfont,
            true,
            sfg,
            TextAlign::Center,
        );

        let mut y = rest.y + 8.0;

        // 2. Live Audio CPU Meter card.
        let cpu_h = 58.0_f32;
        if y + cpu_h <= inner.bottom() {
            let cpu_rect = Rect::new(inner.x, y, inner.w, cpu_h);
            let (ctop, cbot, cbdr) = theme.card_surface(theme.accent.focus, false, false);
            dl.quad_full(
                cpu_rect,
                QuadStyle::gradient(ctop, cbot)
                    .with_radius(theme.radii.badge)
                    .with_border(cbdr, theme.stroke.hairline),
            );
            draw_glass_top_sheen(dl, cpu_rect, theme.radii.badge + 2.0, theme.glass.highlight);
            let ci = cpu_rect.inset(8.0, 6.0);
            let cpu_pct = (audio.cpu_load.max(0.0) * 100.0).min(999.9);
            let peak_pct = (audio.peak_cpu_load.max(0.0) * 100.0).min(999.9);
            let cpu_color = dsp_cpu_color(audio.cpu_load, audio.overloaded, theme);
            let top_row = Rect::new(ci.x, ci.y, ci.w, 15.0);
            dl.text(
                top_row,
                "AUDIO CPU",
                theme.font.caption,
                true,
                theme.text.secondary,
                TextAlign::Left,
            );
            dl.text(
                top_row,
                format!("{cpu_pct:.1}%  ·  peak {peak_pct:.1}%"),
                theme.font.caption,
                true,
                cpu_color,
                TextAlign::Right,
            );

            let bar = Rect::new(ci.x, ci.y + 20.0, ci.w, 11.0);
            dl.rounded(bar, theme.meter.track_bg, 3.0);
            // Subtle 80% caution threshold tick.
            dl.fill(
                Rect::new(bar.x + bar.w * 0.80, bar.y, 1.0, bar.h),
                theme.border.hairline,
            );
            let fill_w = bar.w * audio.cpu_load.clamp(0.0, 1.0);
            if fill_w > 0.5 {
                dl.rounded_glow(
                    Rect::new(bar.x, bar.y, fill_w, bar.h),
                    cpu_color,
                    3.0,
                    if audio.cpu_load >= 0.70 { 0.30 } else { 0.16 },
                );
            }
            if audio.peak_cpu_load > 0.005 {
                let tick_x = (bar.x + bar.w * audio.peak_cpu_load.clamp(0.0, 1.0) - 1.0)
                    .clamp(bar.x, bar.right() - 2.0);
                dl.fill(
                    Rect::new(tick_x, bar.y - 1.0, 2.0, bar.h + 2.0),
                    theme.meter.hold_tick,
                );
            }

            let scale_row = Rect::new(ci.x, ci.y + 34.0, ci.w, 12.0);
            let sfont = theme.font.micro;
            dl.text(
                scale_row,
                "0%",
                sfont,
                false,
                theme.text.muted,
                TextAlign::Left,
            );
            dl.text(
                scale_row,
                "50%",
                sfont,
                false,
                theme.text.muted,
                TextAlign::Center,
            );
            dl.text(
                scale_row,
                "100%",
                sfont,
                false,
                theme.text.muted,
                TextAlign::Right,
            );
            y += cpu_h + 8.0;
        }

        // 3. Xruns & Active Stream telemetry summary card.
        let stream_h = 134.0_f32;
        if y + 72.0 <= inner.bottom() {
            let card_h = stream_h.min(inner.bottom() - y);
            let stream_rect = Rect::new(inner.x, y, inner.w, card_h);
            let (stop, sbot, sbdr) = theme.card_surface(theme.accent.routing, false, false);
            dl.quad_full(
                stream_rect,
                QuadStyle::gradient(stop, sbot)
                    .with_radius(theme.radii.badge)
                    .with_border(sbdr, theme.stroke.hairline),
            );
            draw_glass_top_sheen(
                dl,
                stream_rect,
                theme.radii.badge + 2.0,
                theme.glass.highlight,
            );
            let si = stream_rect.inset(8.0, 6.0);
            let (shdr, sbody) = si.split_top(18.0);
            dl.text(
                shdr,
                "ACTIVE STREAM",
                theme.font.caption,
                true,
                theme.accent.routing,
                TextAlign::Left,
            );
            let xrun_accent = if audio.xrun_count > 0 {
                theme.accent.alert
            } else {
                theme.accent.playhead
            };
            let xrun_text = format!("XRUNS {}", audio.xrun_count);
            let xfont = theme.font.micro;
            let xw = (xrun_text.chars().count() as f32 * theme.char_width(xfont) + 12.0).max(58.0);
            let xrect = Rect::new(shdr.right() - xw, shdr.y, xw, 16.0);
            let (xbg, xbdr, xfg) = theme.pill_colors(xrun_accent, false);
            dl.panel(
                xrect,
                xbg,
                xbdr,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.none,
            );
            dl.text(xrect, xrun_text, xfont, true, xfg, TextAlign::Center);

            let device_str = match &audio.active_output {
                Some(name) => name.clone(),
                None if audio.silent_mode => "Silent clock".into(),
                None => "System Default".into(),
            };
            let buffer_str =
                cadence_app::format_buffer_latency(audio.buffer_frames, audio.sample_rate);
            let channels_str = match audio.channels {
                0 => "—".into(),
                1 => "1 ch (Mono)".into(),
                2 => "2 ch (Stereo)".into(),
                n => format!("{n} ch"),
            };
            let fields = [
                ("Device", device_str),
                ("Rate", cadence_app::format_sample_rate(audio.sample_rate)),
                ("Buffer", buffer_str),
                ("Format", audio.format_label.clone()),
                ("Channels", channels_str),
            ];
            let row_h = 20.0_f32;
            let lbl_w = 68.0_f32;
            let val_w = (sbody.w - lbl_w - 6.0).max(40.0);
            let vcw = theme.char_width(theme.font.caption);
            for (i, (lbl, val)) in fields.iter().enumerate() {
                let ry = sbody.y + 3.0 + i as f32 * row_h;
                if ry + row_h > sbody.bottom() + 1.0 {
                    break;
                }
                dl.text(
                    Rect::new(sbody.x, ry, lbl_w, row_h),
                    *lbl,
                    theme.font.caption,
                    false,
                    theme.text.muted,
                    TextAlign::Left,
                );
                dl.text(
                    Rect::new(sbody.x + lbl_w + 6.0, ry, val_w, row_h),
                    trim_label(val, (val_w / vcw).max(6.0) as usize),
                    theme.font.caption,
                    i == 0,
                    theme.text.primary,
                    TextAlign::Right,
                );
            }
            y += card_h + 8.0;
        }

        // 4. Live Audio Input Metering & Capture Telemetry card.
        let rem_h = inner.bottom() - y;
        let has_out_alert = audio.last_error.is_some() || audio.overloaded || audio.failed;
        let alert_reserve = if has_out_alert { 78.0 } else { 0.0 };
        let input_avail = rem_h - alert_reserve;
        if input_avail >= 78.0 {
            let input_h = 116.0_f32.min(input_avail);
            let input_rect = Rect::new(inner.x, y, inner.w, input_h);
            draw_audio_input_card(dl, input_rect, &audio.input, theme);
            y += input_h + 8.0;
        }

        // 5. Diagnostic Error / Overload Guidance Box (or quiet healthy summary when space permits).
        let rem_area = Rect::new(inner.x, y, inner.w, (inner.bottom() - y).max(0.0));
        if has_out_alert {
            let alert_col = if audio.failed {
                theme.accent.alert
            } else {
                theme.accent.warning_key
            };
            let body_text = audio.last_error.as_deref().unwrap_or(if audio.overloaded {
                "Callback execution exceeded hardware buffer budget; transport paused safely."
            } else {
                "OS audio stream stopped unexpectedly."
            });
            let heading = if audio.failed {
                "! STREAM ERROR"
            } else if audio.overloaded {
                "! OVERLOAD PAUSED"
            } else {
                "! AUDIO DIAGNOSTIC"
            };
            let spec = AlertBoxSpec {
                heading: Some(heading),
                body: body_text,
                footer: Some("Restart audio or increase the buffer size."),
                footer_bold: true,
                max_lines: 4,
                line_h: 15.0,
                pad_x: 8.0,
                pad_y: 6.0,
                min_h: 52.0,
                min_chars: 14,
                accent: Some(alert_col),
                glow: theme.glow.active,
            };
            if let Some(alert_geom) = AlertBoxGeometry::measure(rem_area, &spec, theme) {
                alert_geom.draw(dl, &spec, theme);
            }
        } else {
            let line = if audio.silent_mode {
                "Silent clock active · switch Output or Restart Audio to open hardware stream"
            } else if audio.xrun_count == 0 {
                "Stream healthy · 0 callback overruns · Audio Panic silences tails instantly"
            } else {
                "Stream recovered · raise Buffer Size if xruns continue under heavy voices"
            };
            let spec = AlertBoxSpec {
                heading: None,
                body: line,
                footer: None,
                footer_bold: false,
                max_lines: 2,
                line_h: 16.0,
                pad_x: 8.0,
                pad_y: 6.0,
                min_h: 36.0,
                min_chars: 14,
                accent: None,
                glow: theme.glow.none,
            };
            if let Some(note_geom) = AlertBoxGeometry::measure(rem_area, &spec, theme) {
                note_geom.draw(dl, &spec, theme);
            }
        }
    });
}

fn draw_audio_input_card(dl: &mut DisplayList, area: Rect, input: &AudioInputView, theme: &Theme) {
    let (badge_label, badge_accent, glow) = match input.capture_phase {
        CapturePhase::Recording => (
            format!("● REC {:.1}s", input.captured_sec),
            theme.accent.alert,
            0.24,
        ),
        CapturePhase::Armed => ("○ ARM".into(), theme.accent.warning_key, 0.16),
        CapturePhase::Finishing => ("SAVING…".into(), theme.accent.routing, 0.12),
        CapturePhase::Idle => match input.status {
            AudioInputStatus::Running if input.digital_silence => {
                ("0.0 SILENCE".into(), theme.accent.warning_key, 0.14)
            }
            AudioInputStatus::Running => ("ACTIVE".into(), theme.accent.playhead, 0.08),
            AudioInputStatus::Failed => ("INPUT ERR".into(), theme.accent.alert, 0.18),
            AudioInputStatus::Inactive => ("INACTIVE".into(), theme.text.muted, 0.0),
        },
    };
    let card_border = if input.capture_phase == CapturePhase::Recording
        || input.status == AudioInputStatus::Failed
    {
        theme.subtle_border(theme.accent.alert)
    } else if input.capture_phase == CapturePhase::Armed || input.digital_silence {
        theme.subtle_border(theme.accent.warning_key)
    } else {
        theme.border.hairline
    };
    let (itop, ibot, _) = theme.card_surface(theme.accent.playhead, false, false);
    dl.quad_full(
        area,
        QuadStyle::gradient(itop, ibot)
            .with_radius(theme.radii.badge)
            .with_border(card_border, theme.stroke.hairline)
            .with_emissive(if input.capture_phase == CapturePhase::Recording {
                theme.glow.subtle
            } else {
                theme.glow.none
            }),
    );
    draw_glass_top_sheen(dl, area, theme.radii.badge + 2.0, theme.glass.highlight);
    let inner = area.inset(8.0, 6.0);
    if inner.w < 80.0 || inner.h < 40.0 {
        return;
    }
    dl.with_clip(inner, |dl| {
        // Header: AUDIO INPUT + optional MON pill + status pill.
        let (hdr, body) = inner.split_top(18.0);
        let bfont = theme.font.micro;
        let bcw = theme.char_width(bfont);
        let bw = (badge_label.chars().count() as f32 * bcw + 12.0).clamp(52.0, hdr.w * 0.50);
        let brect = Rect::new(hdr.right() - bw, hdr.y, bw, 16.0);
        let (bbg, _, bfg) = theme.pill_colors(badge_accent, false);
        dl.panel(
            brect,
            bbg,
            theme.focus_ring(badge_accent),
            theme.radii.badge,
            theme.stroke.hairline,
            glow,
        );
        dl.text(
            brect,
            trim_label(&badge_label, ((bw - 8.0) / bcw).max(5.0) as usize),
            bfont,
            true,
            bfg,
            TextAlign::Center,
        );

        let mut right_edge = brect.x - 4.0;
        if input.monitoring && right_edge - hdr.x >= 110.0 {
            let mw = 38.0_f32;
            let mrect = Rect::new(right_edge - mw, hdr.y, mw, 16.0);
            let (mbg, mbdr, mfg) = theme.pill_colors(theme.accent.playhead, false);
            dl.panel(
                mrect,
                mbg,
                mbdr,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.subtle,
            );
            dl.text(mrect, "MON", bfont, true, mfg, TextAlign::Center);
            right_edge = mrect.x - 4.0;
        }
        dl.text(
            Rect::new(hdr.x, hdr.y, (right_edge - hdr.x).max(40.0), 16.0),
            "AUDIO INPUT",
            theme.font.caption,
            true,
            theme.accent.playhead,
            TextAlign::Left,
        );

        let mut cy = body.y + 4.0;

        // Live stereo L/R input peak + hold studio meter (`StereoMeter`).
        let meter_h = 22.0_f32;
        if cy + meter_h <= inner.bottom() {
            let readout_w = 50.0_f32;
            let ch_lbl_w = 14.0_f32;
            let bar_x = body.x + ch_lbl_w + 2.0;
            let bar_w = (body.w - ch_lbl_w - readout_w - 8.0).max(40.0);
            let meter_rect = Rect::new(bar_x, cy, bar_w, meter_h);
            StereoMeter::from_norms(input.meter)
                .clipped(input.clipped)
                .orientation(MeterOrientation::Horizontal)
                .channel_gap(2.0)
                .show_graticules(true)
                .draw(dl, meter_rect, theme);

            let row_h = (meter_h - 2.0) * 0.5;
            for (ch, ch_lbl) in ["L", "R"].into_iter().enumerate() {
                let ry = cy + ch as f32 * (row_h + 2.0);
                dl.text(
                    Rect::new(body.x, ry, ch_lbl_w, row_h),
                    ch_lbl,
                    theme.font.micro,
                    true,
                    theme.text.muted,
                    TextAlign::Left,
                );
                let db_str = if ch == 0 && input.clipped {
                    format!("{:>6}", "CLIP!")
                } else {
                    input.peak_db_labels[ch].clone()
                };
                dl.text(
                    Rect::new(body.right() - readout_w, ry, readout_w, row_h),
                    db_str,
                    theme.font.micro,
                    ch == 0 && input.clipped,
                    if ch == 0 && input.clipped {
                        theme.meter.clip
                    } else {
                        theme.text.secondary
                    },
                    TextAlign::Right,
                );
            }
            cy += meter_h + 5.0;
        }

        // Active input summary / diagnostic guidance lines.
        let mfont = theme.font.micro;
        let max_c = (body.w / theme.char_width(mfont)).floor().max(12.0) as usize;
        if let Some(err) = &input.last_error {
            for line in wrap_text_bounded(err, max_c, 3) {
                if cy + 13.0 > inner.bottom() {
                    break;
                }
                dl.text(
                    Rect::new(body.x, cy, body.w, 13.0),
                    line,
                    mfont,
                    false,
                    theme.accent.alert,
                    TextAlign::Left,
                );
                cy += 13.5;
            }
        } else if let Some(dev) = &input.active_input {
            let fmt_line = if input.sample_rate > 0 {
                format!(
                    "{dev}  ·  {} · {} ch · {} fr",
                    cadence_app::format_sample_rate(input.sample_rate),
                    input.channels.max(1),
                    input.buffer_frames
                )
            } else {
                format!("{dev}  ·  ready (select live audio stream)")
            };
            if cy + 14.0 <= inner.bottom() {
                dl.text(
                    Rect::new(body.x, cy, body.w, 14.0),
                    trim_label(&fmt_line, max_c),
                    mfont,
                    true,
                    theme.text.primary,
                    TextAlign::Left,
                );
                cy += 15.0;
            }
            let rt_str = match input.round_trip_latency_ms {
                Some(rt) => format!("RT ~{rt:.1} ms"),
                None => format!("Trim {:+.1} ms", input.latency_trim_ms),
            };
            let route_line = format!(
                "{}  ·  Mon: {}  ·  {rt_str}",
                input.mode_label, input.monitor_label
            );
            if cy + 14.0 <= inner.bottom() {
                dl.text(
                    Rect::new(body.x, cy, body.w, 14.0),
                    trim_label(&route_line, max_c),
                    mfont,
                    false,
                    theme.text.secondary,
                    TextAlign::Left,
                );
                cy += 15.0;
            }
            if input.digital_silence {
                let silence_tip = if cfg!(target_os = "macos") {
                    "! Pure 0.0 silence · check macOS Privacy & Security → Microphone"
                } else {
                    "! Pure 0.0 silence · check OS Microphone permission or input gain"
                };
                if cy + 14.0 <= inner.bottom() {
                    dl.text(
                        Rect::new(body.x, cy, body.w, 14.0),
                        trim_label(silence_tip, max_c),
                        mfont,
                        true,
                        theme.accent.warning_key,
                        TextAlign::Left,
                    );
                }
            }
        } else {
            for line in wrap_text_bounded(
                "Select an input device for live metering, monitoring and 24-bit WAV recording.",
                max_c,
                3,
            ) {
                if cy + 13.0 > inner.bottom() {
                    break;
                }
                dl.text(
                    Rect::new(body.x, cy, body.w, 13.0),
                    line,
                    mfont,
                    false,
                    theme.text.muted,
                    TextAlign::Left,
                );
                cy += 13.5;
            }
        }
    });
}

fn draw_midi_tab(
    dl: &mut DisplayList,
    area: Rect,
    view: &MidiDeckView,
    scroll_offset: Option<usize>,
    theme: &Theme,
) {
    let sections =
        DevicesDeckGeometry::midi_sections(area, view.recording || view.learn_target.is_some());
    // 1. Live ARM / LEARN status strip (rendered only when recording or MIDI Learn is active).
    if let Some(banner) = sections.banner {
        draw_live_status_banner(dl, banner, view, theme);
    }

    // 2. Upper visualizers (8 RGB Pads + 8 Focused Smart Macros) when tall enough to keep
    //    `DEVICE & PROFILE` + `MAPPINGS` spacious below.
    if let Some((pads_rect, macros_rect)) = sections.upper_vis {
        draw_pads_panel(dl, pads_rect, view, theme);
        draw_macros_panel(dl, macros_rect, view, theme);
    }

    // 3. Lower split: Unified `DEVICE & PROFILE` + `MAPPINGS` inspector (66%) + Live Monitor (34%).
    if let Some((inspector_rect, log_rect)) = sections.lower {
        draw_inspector_panel(dl, inspector_rect, view, scroll_offset, theme);
        if let Some(log_rect) = log_rect {
            draw_log_panel(dl, log_rect, view, theme);
        }
    }
}

struct BannerBadge<'a> {
    label: &'a str,
    accent: Color,
}

fn draw_banner_badge(
    dl: &mut DisplayList,
    x: &mut f32,
    row: Rect,
    badge: BannerBadge<'_>,
    theme: &Theme,
) {
    let cw = theme.char_width(theme.font.small);
    let text = badge.label;
    let w = (text.chars().count() as f32 * cw + 14.0).min((row.right() - *x).max(0.0));
    if w < 24.0 || *x + w > row.right() + 0.5 {
        return;
    }
    let rect = Rect::new(*x, row.y + 2.0, w, 24.0);
    let (bg, _, fg) = theme.pill_colors(badge.accent, false);
    dl.panel(
        rect,
        bg,
        theme.focus_ring(badge.accent),
        theme.radii.pill,
        theme.stroke.hairline,
        theme.glow.focus_border,
    );
    dl.text(
        rect.inset(6.0, 0.0),
        trim_label(text, ((w - 12.0) / cw) as usize),
        theme.font.small,
        true,
        fg,
        TextAlign::Center,
    );
    *x += w + 6.0;
}

fn draw_live_status_banner(dl: &mut DisplayList, area: Rect, view: &MidiDeckView, theme: &Theme) {
    let mut x = area.x;
    if view.recording {
        draw_banner_badge(
            dl,
            &mut x,
            area,
            BannerBadge {
                label: "● REC · NOTE+CC",
                accent: theme.accent.alert,
            },
            theme,
        );
        if let Some(target) = &view.cc_last_recorded {
            let cc_lbl = format!("CC● {}", trim_label(target, 22));
            draw_banner_badge(
                dl,
                &mut x,
                area,
                BannerBadge {
                    label: &cc_lbl,
                    accent: theme.accent.modulation,
                },
                theme,
            );
        }
    }
    if let Some(target) = &view.learn_target {
        let learn_lbl = format!("LEARN: {}", trim_label(target, 28));
        draw_banner_badge(
            dl,
            &mut x,
            area,
            BannerBadge {
                label: &learn_lbl,
                accent: theme.accent.warning_key,
            },
            theme,
        );
    }
}

fn draw_pads_panel(dl: &mut DisplayList, area: Rect, view: &MidiDeckView, theme: &Theme) {
    let inner = glass_panel_shell(theme.radii.panel, 8.0, 6.0).draw(dl, area, theme);
    let grid = Grid4x2Geometry::measure(inner);
    dl.text(
        grid.header,
        format!(
            "PERFORMANCE PADS  ·  {}",
            view.pad_mode_label.to_uppercase()
        ),
        theme.font.caption,
        true,
        theme.accent.modulation,
        TextAlign::Left,
    );
    let cw = theme.char_width(theme.font.small);

    for (idx, pad) in view.pads.iter().take(8).enumerate() {
        let rect = grid.cell(idx);
        let led = theme.hardware_led(pad.rgb.0, pad.rgb.1, pad.rgb.2, 1.0);
        let bg = theme.hardware_led(
            pad.rgb.0,
            pad.rgb.1,
            pad.rgb.2,
            if pad.lit { 0.24 } else { 0.11 },
        );
        let border = theme.hardware_led(
            pad.rgb.0,
            pad.rgb.1,
            pad.rgb.2,
            if pad.lit { 0.92 } else { 0.45 },
        );
        dl.panel(
            rect,
            bg,
            border,
            theme.radii.badge,
            if pad.lit {
                theme.stroke.focus
            } else {
                theme.stroke.hairline
            },
            if pad.lit { 0.35 } else { 0.05 },
        );
        // Crisp top RGB LED bar mirroring hardware pad illumination.
        dl.rounded_glow(
            Rect::new(rect.x + 5.0, rect.y + 4.0, (rect.w - 10.0).max(4.0), 3.0),
            led,
            1.5,
            if pad.lit { 0.55 } else { 0.15 },
        );
        let top_row = Rect::new(rect.x + 6.0, rect.y + 10.0, rect.w - 12.0, 14.0);
        dl.text(
            top_row,
            format!("P{}", pad.index + 1),
            theme.font.caption,
            true,
            theme.text.primary,
            TextAlign::Left,
        );
        dl.text(
            top_row,
            &pad.note_badge,
            theme.font.micro,
            false,
            theme.text.muted,
            TextAlign::Right,
        );
        let max_c = ((rect.w - 12.0) / cw).max(3.0) as usize;
        dl.text(
            Rect::new(rect.x + 6.0, rect.bottom() - 18.0, rect.w - 12.0, 16.0),
            trim_label(&pad.label, max_c),
            theme.font.caption,
            pad.lit,
            if pad.lit {
                theme.text.primary
            } else {
                theme.text.secondary
            },
            TextAlign::Left,
        );
    }
}

fn draw_macros_panel(dl: &mut DisplayList, area: Rect, view: &MidiDeckView, theme: &Theme) {
    let inner = glass_panel_shell(theme.radii.panel, 8.0, 6.0).draw(dl, area, theme);
    let grid = Grid4x2Geometry::measure(inner);
    let hdr_text = if view.project_macro_count > 0 {
        format!(
            "PROJECT + SMART MACROS ({}/8 PROJECT  ·  KNOBS 1–8)",
            view.project_macro_count
        )
    } else {
        "FOCUSED SMART MACROS (KNOBS 1–8)".into()
    };
    dl.text(
        grid.header,
        hdr_text,
        theme.font.caption,
        true,
        if view.project_macro_count > 0 {
            theme.accent.modulation
        } else {
            theme.accent.focus
        },
        TextAlign::Left,
    );
    let cw = theme.char_width(theme.font.small);

    for (idx, mac) in view.macros.iter().take(8).enumerate() {
        let rect = grid.cell(idx);
        let mac_accent = if mac.automated {
            theme.accent.modulation
        } else if mac.is_project_macro {
            theme.track_color(mac.slot)
        } else {
            theme.accent.focus
        };
        let (mtop, mbot, _) = theme.card_surface(mac_accent, mac.is_project_macro, false);
        dl.quad_full(
            rect,
            QuadStyle::gradient(mtop, mbot)
                .with_radius(theme.radii.badge)
                .with_border(theme.border.hairline, theme.stroke.hairline)
                .with_emissive(if mac.automated {
                    theme.glow.active
                } else {
                    theme.glow.none
                }),
        );
        draw_glass_top_sheen(dl, rect, theme.radii.badge + 1.0, theme.glass.highlight);
        let top = Rect::new(rect.x + 6.0, rect.y + 4.0, rect.w - 12.0, 14.0);
        let slot_tag = if mac.automated {
            format!("M{}·MOD", mac.slot + 1)
        } else if mac.is_project_macro {
            format!("M{}·{}t", mac.slot + 1, mac.binding_count)
        } else {
            format!("M{}", mac.slot + 1)
        };
        dl.text(
            top,
            slot_tag,
            theme.font.caption,
            true,
            mac_accent,
            TextAlign::Left,
        );
        if let Some(cc) = &mac.cc_badge {
            dl.text(
                top,
                cc,
                theme.font.micro,
                false,
                theme.accent.warning_key,
                TextAlign::Right,
            );
        }
        let mid_y = rect.y + 18.0;
        let val_font = theme.font.micro;
        let val_cw = theme.char_width(val_font);
        let max_val_w = ((rect.w - 12.0) * 0.48).max(36.0);
        let val_w =
            (mac.value_display.chars().count() as f32 * val_cw + 6.0).clamp(36.0, max_val_w);
        let lbl_w = (rect.w - 12.0 - val_w - 4.0).max(20.0);
        let max_c = (lbl_w / cw).max(4.0) as usize;
        dl.text(
            Rect::new(rect.x + 6.0, mid_y, lbl_w, 15.0),
            trim_label(&mac.label, max_c),
            theme.font.caption,
            mac.is_project_macro,
            theme.text.primary,
            TextAlign::Left,
        );
        let max_val_c = (val_w / val_cw).max(4.0) as usize;
        dl.text(
            Rect::new(rect.right() - 6.0 - val_w, mid_y, val_w, 15.0),
            trim_label(&mac.value_display, max_val_c),
            val_font,
            false,
            if mac.automated {
                theme.accent.modulation
            } else {
                theme.text.secondary
            },
            TextAlign::Right,
        );
        // Smooth horizontal normalized fill bar at bottom of macro card.
        let bar = Rect::new(
            rect.x + 6.0,
            rect.bottom() - 10.0,
            (rect.w - 12.0).max(4.0),
            5.0,
        );
        dl.rounded(bar, theme.meter.track_bg, 2.5);
        let fw = bar.w * mac.normalized.clamp(0.0, 1.0);
        if fw > 0.5 {
            dl.rounded_glow(
                Rect::new(bar.x, bar.y, fw, bar.h),
                mac_accent,
                2.5,
                if mac.automated { 0.36 } else { 0.22 },
            );
        }
    }
}

enum InspectorItem<'a> {
    Header {
        title: String,
        accent: Color,
    },
    Device(usize, &'a MidiDeviceRowView),
    Mapping {
        idx: usize,
        row: &'a MidiMappingRowView,
    },
    EmptyMappings,
}

fn draw_inspector_panel(
    dl: &mut DisplayList,
    area: Rect,
    view: &MidiDeckView,
    scroll_offset: Option<usize>,
    theme: &Theme,
) {
    let shell = InspectorShellGeometry::open(dl, area, theme);
    let body = shell.body;
    let footer = shell.footer;

    let hdr_h = 18.0_f32;
    let geometry = DeviceRowGeometry::measure(
        body,
        66.,
        view.device_rows.iter().map(|row| row.detail.as_str()),
        theme,
    );
    let dev_h = geometry.row_h;
    let map_h = 24.0_f32;

    let mut items: Vec<(f32, f32, InspectorItem<'_>)> =
        Vec::with_capacity(view.device_rows.len() + view.mappings.len() + 3);
    let mut y_acc = 0.0_f32;
    let mut sel_top = 0.0_f32;
    let mut sel_bot = dev_h;
    let total_rows = view.device_rows.len() + view.mappings.len();
    let clamped_override = scroll_offset.map(|r| r.min(total_rows.saturating_sub(1)));
    let mut override_top: Option<f32> = None;

    let dev_group_top = y_acc;
    items.push((
        y_acc,
        hdr_h,
        InspectorItem::Header {
            title: "DEVICE & PROFILE".into(),
            accent: theme.accent.focus,
        },
    ));
    y_acc += hdr_h + 2.0;

    for (dev_idx, row) in view.device_rows.iter().enumerate() {
        let anchor_top = if row.kind == MidiDeviceRowKind::Input {
            dev_group_top
        } else {
            y_acc
        };
        if row.selected {
            sel_top = anchor_top;
            sel_bot = y_acc + dev_h;
        }
        if clamped_override == Some(dev_idx) {
            override_top = Some(anchor_top);
        }
        items.push((y_acc, dev_h, InspectorItem::Device(dev_idx, row)));
        y_acc += dev_h + 2.0;
    }

    y_acc += 6.0;
    let map_group_top = y_acc;
    let map_title = if view.user_mapping_count > 0 {
        format!(
            "MAPPINGS ({}  ·  {} USER)",
            view.mappings.len(),
            view.user_mapping_count
        )
    } else {
        format!("MAPPINGS ({})", view.mappings.len())
    };
    items.push((
        y_acc,
        hdr_h,
        InspectorItem::Header {
            title: map_title,
            accent: theme.accent.routing,
        },
    ));
    y_acc += hdr_h + 2.0;

    if view.mappings.is_empty() {
        items.push((y_acc, 24.0, InspectorItem::EmptyMappings));
        y_acc += 26.0;
    } else {
        for (idx, row) in view.mappings.iter().enumerate() {
            let anchor_top = if idx == 0 { map_group_top } else { y_acc };
            if row.selected {
                sel_top = anchor_top;
                sel_bot = y_acc + map_h;
            }
            if clamped_override == Some(view.device_rows.len() + idx) {
                override_top = Some(anchor_top);
            }
            items.push((y_acc, map_h, InspectorItem::Mapping { idx, row }));
            y_acc += map_h + 2.0;
        }
    }

    let total_h = y_acc;
    let (max_scroll, scrollbar_w, content_w) = shell.scroll_metrics(total_h);
    let scroll_y = if let Some(top) = override_top {
        top.clamp(0.0, max_scroll)
    } else {
        crate::widgets::compute_grouped_scroll_y(total_h, body.h, sel_top, sel_bot).0
    };
    let cw = theme.char_width(theme.font.small);

    dl.with_clip(body, |dl| {
        for (iy, ih, item) in items {
            let y = body.y + iy - scroll_y;
            if y + ih < body.y - 2.0 || y > body.bottom() + 2.0 {
                continue;
            }
            let r = Rect::new(body.x, y, content_w, ih);
            match item {
                InspectorItem::Header { title, accent } => {
                    dl.text(
                        Rect::new(r.x + 2.0, r.y, r.w - 4.0, r.h),
                        title,
                        theme.font.caption,
                        true,
                        accent,
                        TextAlign::Left,
                    );
                }
                InspectorItem::Device(dev_idx, row) => {
                    draw_device_row(dl, r, row, geometry, theme);
                    dl.push_hit_rect(r, HitTarget::Devices(DevicesHit::Row(dev_idx)));
                }
                InspectorItem::Mapping { idx, row } => {
                    draw_mapping_row(dl, r, idx, row, cw, theme);
                    dl.push_hit_rect(
                        r,
                        HitTarget::Devices(DevicesHit::Row(view.device_rows.len() + idx)),
                    );
                }
                InspectorItem::EmptyMappings => {
                    let max_c = ((r.w - 12.0) / cw).max(16.0) as usize;
                    dl.text(
                        Rect::new(r.x + 6.0, r.y, r.w - 12.0, r.h),
                        trim_label("No MIDI mappings in this profile.", max_c),
                        theme.font.small,
                        false,
                        theme.text.muted,
                        TextAlign::Left,
                    );
                }
            }
        }

        crate::widgets::draw_vertical_scrollbar(
            dl,
            body,
            scrollbar_w,
            total_h,
            scroll_y,
            max_scroll,
            theme,
        );
    });

    // Position across both device and mapping groups.
    let total_rows = view.device_rows.len() + view.mappings.len();
    let pos_text = format!("{}/{}", view.cursor + 1, total_rows.max(1));
    dl.text(
        footer,
        pos_text,
        theme.font.caption,
        false,
        theme.text.muted,
        TextAlign::Right,
    );
}

fn draw_device_row(
    dl: &mut DisplayList,
    r: Rect,
    row: &MidiDeviceRowView,
    geometry: DeviceRowGeometry,
    theme: &Theme,
) {
    if row.alert {
        dl.panel(
            r,
            theme.tint_surface(theme.accent.alert, 0.22),
            theme.subtle_border(theme.accent.alert),
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.subtle,
        );
    } else {
        dl.panel(
            r,
            theme.dimmed(theme.surface.elevated, theme.opacity.subdued),
            theme.border.hairline,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.none,
        );
    }

    let (label, val_pill, detail) = geometry.cells(r, theme);
    dl.text(
        label,
        trim_label(row.label, theme.fit_chars(label.w, theme.font.small)),
        theme.font.small,
        true,
        if row.alert {
            theme.accent.alert
        } else {
            theme.text.secondary
        },
        TextAlign::Left,
    );

    let (vbg, vbdr, vfg) = if row.alert {
        let (bg, _, fg) = theme.pill_colors(theme.accent.alert, false);
        (bg, theme.focus_ring(theme.accent.alert), fg)
    } else if row.active {
        (
            theme.tint_surface(theme.accent.playhead, 0.35),
            theme.subtle_border(theme.accent.playhead),
            theme.text.primary,
        )
    } else {
        (
            theme.surface.recessed,
            theme.border.subtle,
            theme.text.secondary,
        )
    };
    dl.panel(
        val_pill,
        vbg,
        vbdr,
        theme.radii.badge,
        theme.stroke.hairline,
        if row.alert {
            theme.glow.active
        } else {
            theme.glow.none
        },
    );
    let val_display = if row.alert {
        format!("! {}", row.value)
    } else {
        row.value.clone()
    };
    dl.text(
        val_pill.inset(6.0, 0.0),
        trim_label(
            &val_display,
            theme.fit_chars(val_pill.w - 12., theme.font.caption),
        ),
        theme.font.caption,
        row.active || row.alert,
        vfg,
        TextAlign::Left,
    );

    dl.text(
        detail,
        row.detail.as_str(),
        theme.font.micro,
        row.alert,
        if row.alert {
            theme.accent.alert
        } else {
            theme.text.secondary
        },
        TextAlign::Left,
    );
}

fn draw_mapping_row(
    dl: &mut DisplayList,
    r: Rect,
    idx: usize,
    row: &MidiMappingRowView,
    cw: f32,
    theme: &Theme,
) {
    if row.learning {
        let (lbg, _, _) = theme.pill_colors(theme.accent.warning_key, false);
        dl.panel(
            r,
            lbg,
            theme.focus_ring(theme.accent.warning_key),
            theme.radii.badge,
            theme.stroke.focus,
            theme.glow.focus_border,
        );
    } else if idx % 2 == 1 {
        dl.rounded(
            r,
            theme.dimmed(theme.surface.elevated, theme.opacity.muted),
            theme.radii.badge,
        );
    }

    let src_w = 112.0_f32.min(r.w * 0.25);
    let mode_w = 48.0;
    let flags_w = 104.0_f32.min(r.w * 0.22);
    let bar_w = if r.w >= 460.0 { 72.0 } else { 0.0 };
    let tgt_w = (r.w - src_w - mode_w - flags_w - bar_w - 22.0).max(60.0);

    dl.text(
        Rect::new(r.x + 6.0, r.y, src_w, r.h),
        if row.learning {
            "◉ LEARN…".to_string()
        } else {
            trim_label(&row.source, (src_w / cw) as usize)
        },
        theme.font.small,
        row.learning,
        if row.learning {
            theme.accent.warning_key
        } else {
            theme.accent.focus
        },
        TextAlign::Left,
    );
    dl.text(
        Rect::new(r.x + 8.0 + src_w, r.y, mode_w, r.h),
        row.mode,
        theme.font.caption,
        false,
        theme.accent.modulation,
        TextAlign::Center,
    );
    dl.text(
        Rect::new(r.x + 12.0 + src_w + mode_w, r.y, tgt_w, r.h),
        trim_label(&row.target, (tgt_w / cw) as usize),
        theme.font.small,
        row.learning,
        theme.text.primary,
        TextAlign::Left,
    );

    if bar_w > 0.0 {
        if let Some(norm) = row.live_norm {
            let bx = r.right() - flags_w - bar_w - 10.0;
            let track = Rect::new(bx, r.y + r.h * 0.5 - 3.0, bar_w, 6.0);
            dl.rounded(track, theme.meter.track_bg, 3.0);
            let fw = track.w * norm.clamp(0.0, 1.0);
            if fw > 0.5 {
                dl.rounded(
                    Rect::new(track.x, track.y, fw, track.h),
                    theme.accent.routing,
                    3.0,
                );
            }
        }
    }
    dl.text(
        Rect::new(r.right() - flags_w - 6.0, r.y, flags_w, r.h),
        trim_label(&row.flags, (flags_w / cw) as usize),
        theme.font.caption,
        row.is_user,
        if row.is_user {
            theme.accent.warning_key
        } else {
            theme.text.muted
        },
        TextAlign::Right,
    );
}

fn draw_log_panel(dl: &mut DisplayList, area: Rect, view: &MidiDeckView, theme: &Theme) {
    let inner = glass_panel_shell(theme.radii.panel, 8.0, 6.0).draw(dl, area, theme);
    let (hdr, body) = inner.split_top(20.0);
    let hdr_text = if view.recording {
        match &view.cc_last_recorded {
            Some(target) => format!("LIVE MIDI MONITOR  ·  ● REC CC: {}", trim_label(target, 20)),
            None => "LIVE MIDI MONITOR  ·  ● REC · NOTE+CC".into(),
        }
    } else {
        "LIVE MIDI MONITOR".into()
    };
    let max_hdr = ((hdr.w - 4.0) / theme.char_width(theme.font.caption)).max(10.0) as usize;
    dl.text(
        hdr,
        trim_label(&hdr_text, max_hdr),
        theme.font.caption,
        true,
        if view.recording {
            theme.accent.alert
        } else {
            theme.accent.playhead
        },
        TextAlign::Left,
    );
    let body = if let Some(err) = &view.midi_out_error {
        let spec = AlertBoxSpec {
            heading: Some("! MIDI OUT ERROR"),
            body: err,
            footer: Some("Reconnect the MIDI output or rescan devices."),
            footer_bold: false,
            max_lines: 2,
            line_h: 14.0,
            pad_x: 7.0,
            pad_y: 4.0,
            min_h: 34.0,
            min_chars: 12,
            accent: Some(theme.accent.alert),
            glow: theme.glow.subtle,
        };
        if let Some(alert_geom) = AlertBoxGeometry::measure(body, &spec, theme) {
            alert_geom.draw(dl, &spec, theme);
            let (_, lower) = body.split_top(alert_geom.outer.h);
            Rect::new(lower.x, lower.y + 6.0, lower.w, (lower.h - 6.0).max(0.0))
        } else {
            Rect::ZERO
        }
    } else {
        body
    };
    if body.h < 18.0 {
        return;
    }
    if view.log.is_empty() {
        dl.text(
            body,
            "Waiting for MIDI input…\nMove a knob, fader, pad,\nor play a note.",
            theme.font.small,
            false,
            theme.text.muted,
            TextAlign::Left,
        );
        return;
    }
    let row_h = 20.0;
    let max_rows = (body.h / row_h).floor().max(1.0) as usize;
    let cw = theme.char_width(theme.font.caption);
    for (idx, entry) in view.log.iter().take(max_rows).enumerate() {
        let r = Rect::new(body.x, body.y + idx as f32 * row_h, body.w, row_h - 1.0);
        let src_w = 88.0_f32.min(r.w * 0.34);
        let val_w = 54.0_f32.min(r.w * 0.22);
        let act_w = (r.w - src_w - val_w - 8.0).max(40.0);
        let alpha = if idx == 0 {
            1.0
        } else {
            (1.0 - idx as f32 * 0.06).max(0.45)
        };
        dl.text(
            Rect::new(r.x, r.y, src_w, r.h),
            trim_label(&entry.source, (src_w / cw) as usize),
            theme.font.caption,
            idx == 0,
            theme.dimmed(theme.accent.playhead, alpha),
            TextAlign::Left,
        );
        dl.text(
            Rect::new(r.x + src_w + 4.0, r.y, val_w, r.h),
            trim_label(&entry.value, (val_w / cw) as usize),
            theme.font.caption,
            false,
            theme.dimmed(theme.accent.warning_key, alpha),
            TextAlign::Left,
        );
        dl.text(
            Rect::new(r.x + src_w + val_w + 8.0, r.y, act_w, r.h),
            trim_label(&entry.action, (act_w / cw) as usize),
            theme.font.caption,
            false,
            theme.dimmed(theme.text.secondary, alpha),
            TextAlign::Left,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_deck_geometry_and_shared_shells_scale_across_ui_scales() {
        for scale in [0.85_f32, 1.0, 1.5] {
            let theme = Theme::cadence_dark();
            let design = Rect::new(0.0, 0.0, 960.0 / scale, 600.0 / scale);
            let deck = DevicesDeckGeometry::measure(design, &theme)
                .expect("standard Devices deck must fit at every UI scale");
            let content = deck.content.expect("content area must fit");
            assert!(deck.tab_bar.bottom() <= content.y);

            let (inspector, health) = DevicesDeckGeometry::audio_columns(content);
            if let Some(health) = health {
                assert!(inspector.right() < health.x);
            }

            let midi = DevicesDeckGeometry::midi_sections(content, true);
            assert!(midi.banner.is_some());
            if let Some((pads, macros)) = midi.upper_vis {
                assert!(pads.right() < macros.x);
                let grid = Grid4x2Geometry::measure(pads.inset(8.0, 6.0));
                assert!(grid.cell(0).right() < grid.cell(1).x);
                assert!(grid.cell(0).bottom() < grid.cell(4).y);
            }

            let shell = InspectorShellGeometry::measure(inspector.inset(8.0, 6.0));
            assert!(shell.body.bottom() <= shell.footer.y);
            let (max_scroll, scrollbar_w, content_w) = shell.scroll_metrics(shell.body.h + 120.0);
            assert!(max_scroll > 0.0 && scrollbar_w > 0.0 && content_w < shell.body.w);

            let alert_spec = AlertBoxSpec {
                heading: Some("! STREAM ERROR"),
                body:
                    "Callback execution exceeded hardware buffer budget; transport paused safely.",
                footer: Some("Restart audio or increase the buffer size."),
                footer_bold: true,
                max_lines: 4,
                line_h: 15.0,
                pad_x: 8.0,
                pad_y: 6.0,
                min_h: 52.0,
                min_chars: 14,
                accent: Some(theme.accent.alert),
                glow: theme.glow.active,
            };
            let alert =
                AlertBoxGeometry::measure(Rect::new(0.0, 0.0, 300.0, 160.0), &alert_spec, &theme)
                    .expect("alert box must fit in 300x160");
            assert!(!alert.wrapped.is_empty());
            assert!(alert.outer.h <= 160.0 && alert.outer.h >= 52.0);

            // Minimum size check happens inside scaled design coordinates.
            let tight_design = Rect::new(0.0, 0.0, 180.0, 100.0).scale(scale.recip());
            assert_eq!(
                DevicesDeckGeometry::measure(tight_design, &theme).is_some(),
                tight_design.w >= DEVICES_MIN_W && tight_design.h >= DEVICES_MIN_H
            );
        }
    }
}
