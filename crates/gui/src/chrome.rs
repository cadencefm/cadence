//! Top transport chrome bar, deck frames, breadcrumb trail, and bottom mode/hints/status strip.
use crate::display::{DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{ChromeHit, HitTarget};
use crate::theme::{Color, Theme};
use crate::widgets::primitives::draw_glass_top_sheen;
use cadence_app::layout::{DropZone, SplitAxis, TileId};
#[cfg(test)]
use cadence_app::view::{CapturePhase, FollowMode};
use cadence_app::view::{ChromeModeBadgeTone, ChromeView, UiModeKind};

fn trim_to_width(text: &str, width: f32, font_size: f32, theme: &Theme) -> String {
    let cw = theme.char_width(font_size).max(1.0);
    let max_chars = (width / cw).floor().max(0.0) as usize;
    crate::display::trim_label(text, max_chars)
}

mod header;
pub use header::draw_header;

/// A trail shows a contiguous suffix of the navigation history. Keep the source
/// indices for pointer navigation even when some parents scroll out of view.
struct TrailLayout {
    first: usize,
    prefix: bool,
    current: String,
}

const CRUMB_GAP_CELLS: usize = 3;
const OMITTED_CELLS: usize = 1 + CRUMB_GAP_CELLS;

fn fit_trail_layout(trail: &[String], max_chars: usize) -> Option<TrailLayout> {
    let (current, parents) = trail.split_last()?;
    if max_chars == 0 {
        return None;
    }
    let mut first = parents.len();
    let mut used = current.chars().count();
    for (index, parent) in parents.iter().enumerate().rev() {
        let next = used + CRUMB_GAP_CELLS + parent.chars().count();
        let prefix = if index == 0 { 0 } else { OMITTED_CELLS };
        if next + prefix > max_chars {
            break;
        }
        used = next;
        first = index;
    }

    // On very small tiles give the current name priority over the ellipsis.
    let prefix = first > 0 && max_chars >= OMITTED_CELLS + 5;
    let current_limit = if prefix {
        max_chars - OMITTED_CELLS
    } else {
        max_chars
    };
    Some(TrailLayout {
        first,
        prefix,
        current: crate::display::trim_label(current, current_limit),
    })
}

/// Paint each crumb and its hit rectangle from the same advance. The current
/// location gets an inset highlight and the older entries stay quiet.
fn draw_trail_inline(dl: &mut DisplayList, area: Rect, trail: &[String], theme: &Theme) -> f32 {
    let font = theme.font.small;
    let cell = theme.char_width(font);
    let pad = theme.space.xs;
    let inner = area.inset(pad, 0.0);
    let Some(layout) = fit_trail_layout(trail, theme.fit_chars(inner.w, font)) else {
        return 0.0;
    };
    let mut row = crate::widgets::HStack::new(inner, 0.0);
    dl.with_clip(area, |dl| {
        if layout.prefix {
            dl.text(
                row.take_full(cell),
                "…",
                font,
                false,
                theme.text.muted,
                TextAlign::Center,
            );
        }
        for (index, crumb) in trail.iter().enumerate().skip(layout.first) {
            if layout.prefix || index > layout.first {
                let separator = row.take_full(cell * CRUMB_GAP_CELLS as f32);
                dl.text(
                    separator,
                    "›",
                    font,
                    false,
                    theme.text.muted,
                    TextAlign::Center,
                );
            }
            let current = index + 1 == trail.len();
            let text = if current { &layout.current } else { crumb };
            let label = row.take_full(text.chars().count() as f32 * cell);
            let hit = label.inset(-pad, 0.0).intersect(area);
            let ink = if current {
                let (fill, _, ink) = theme.pill_colors(theme.accent.focus, true);
                dl.rounded(hit, fill, theme.radii.badge);
                ink
            } else {
                theme.text.secondary
            };
            dl.text(label, text, font, current, ink, TextAlign::Left);
            dl.push_hit_rect(hit, HitTarget::Chrome(ChromeHit::TrailCrumb(index)));
        }
    });
    (row.cursor_x() + pad - area.x).min(area.w)
}

/// Single-row navigation and status bar. Neither a deep trail nor a search
/// prompt can displace the mode or palette controls.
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
            Rect::new(area.x, area.y, area.w, theme.stroke.hairline),
            theme.border.hairline,
        );
        let row = area.inset(theme.scale_px(10.), theme.scale_px(3.));
        if row.is_empty() {
            return;
        }

        let gap = theme.space.sm;
        let font = theme.font.caption;
        let cell = theme.char_width(font);
        let width = |text: &str| text.chars().count() as f32 * cell + theme.space.md;
        let mode_text = chrome.mode_name;
        let accent = match chrome.mode_badge_tone {
            ChromeModeBadgeTone::Jam | ChromeModeBadgeTone::Stage => theme.accent.jam,
            ChromeModeBadgeTone::Edit | ChromeModeBadgeTone::ValueEntry => theme.accent.edit,
            ChromeModeBadgeTone::CommandModal => theme.accent.warning_key,
            ChromeModeBadgeTone::Focus => theme.accent.focus,
        };
        let palette_width = width("Palette").max(theme.scale_px(60.));
        let (left, palette) = row.split_right(palette_width.min(row.w * 0.36));
        let mode_width = width(mode_text).max(theme.scale_px(56.)).min(left.w * 0.40);
        let (mode, body) = left.split_left(mode_width);
        let (fill, _, ink) = theme.pill_colors(accent, false);
        dl.panel(
            mode,
            fill,
            theme.subtle_border(accent),
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.subtle,
        );
        dl.text(
            mode,
            trim_to_width(mode_text, mode.w - theme.space.xs, font, theme),
            font,
            true,
            ink,
            TextAlign::Center,
        );
        dl.push_hit_rect(mode, HitTarget::Chrome(ChromeHit::ModeToggle));

        dl.panel(
            palette,
            theme.surface.elevated,
            theme.border.hairline,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.none,
        );
        dl.text(
            palette,
            trim_to_width("Palette", palette.w - theme.space.xs, font, theme),
            font,
            true,
            theme.text.secondary,
            TextAlign::Center,
        );
        dl.push_hit_rect(palette, HitTarget::Chrome(ChromeHit::PaletteOpen));

        let body = body.inset(gap, 0.0);
        if body.is_empty() {
            return;
        }
        let has_status = !chrome.status.is_empty();
        let message = if has_status {
            &chrome.status
        } else {
            &chrome.selection_label
        };
        let echo_needed = chrome.search_line.is_some() || !message.is_empty();
        // Keep at least half the free row for feedback, regardless of the
        // project names. Short trails give unused space back to the echo.
        let nav_width = if echo_needed {
            (body.w * 0.48 - gap).max(0.0)
        } else {
            body.w
        };
        let nav = body.split_left(nav_width).0;
        let used = draw_trail_inline(dl, nav, &chrome.trail, theme);
        if !echo_needed {
            return;
        }
        let echo = if used > 0.0 {
            let divider = Rect::new(
                body.x + used + gap,
                body.y + theme.stroke.accent,
                theme.stroke.hairline,
                (body.h - 2.0 * theme.stroke.accent).max(0.0),
            );
            dl.fill(divider, theme.border.hairline);
            body.split_left(used + 2.0 * gap + divider.w).1
        } else {
            body
        };
        if let Some(search) = &chrome.search_line {
            let input = echo.inset(theme.space.xs, 0.0);
            let room = theme.fit_chars(input.w, theme.font.small);
            if room >= 3 {
                // Preserve the edit cursor and the most recently typed characters.
                let count = search.chars().count();
                let text = if count + 2 <= room {
                    format!("/{search}▏")
                } else {
                    let tail = search.chars().skip(count - (room - 3)).collect::<String>();
                    format!("/…{tail}▏")
                };
                dl.panel(
                    echo,
                    theme.surface.recessed,
                    theme.focus_ring(theme.accent.focus),
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.subtle,
                );
                dl.text(
                    input,
                    text,
                    theme.font.small,
                    true,
                    theme.text.primary,
                    TextAlign::Left,
                );
            }
        } else {
            let alert = has_status && chrome.status_alert;
            let ink = if alert {
                theme.accent.alert
            } else if has_status {
                theme.text.primary
            } else {
                theme.text.secondary
            };
            dl.text(
                echo,
                trim_to_width(message, echo.w, theme.font.small, theme),
                theme.font.small,
                alert,
                ink,
                TextAlign::Left,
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

/// Compute the logical header strip and inset body rects for a deck outer `area` at `ui_scale`.
fn deck_frame_parts(area: Rect, ui_scale: f32) -> (Rect, Rect) {
    let (hdr, body) = area
        .inset(DECK_FRAME_BORDER_INSET, DECK_FRAME_BORDER_INSET)
        .split_top(deck_frame_header_height(ui_scale));
    (hdr, body.inset(6.0, 5.0))
}

/// Compute the logical header strip rect for a deck outer `area` at `ui_scale`.
pub fn deck_frame_header_rect_scaled(area: Rect, ui_scale: f32) -> Rect {
    deck_frame_parts(area, ui_scale).0
}

/// Compute the logical inner content rect returned by [`draw_deck_frame`] for `area` at `ui_scale`.
pub fn deck_frame_inner_rect_scaled(area: Rect, ui_scale: f32) -> Rect {
    deck_frame_parts(area, ui_scale).1
}

/// One text budget for titles, adjacent actions and trailing badges.
pub(crate) struct DeckHeaderGeometry {
    title: Rect,
    badge: Rect,
    pub actions: Rect,
}

impl DeckHeaderGeometry {
    const BADGE_PADDING: f32 = 16.0;

    /// Starting with an unbadged header, leave the requested width for actions
    /// and give only the remaining space to the trailing summary.
    pub(crate) fn badge_capacity_after(&self, action_width: f32, theme: &Theme) -> usize {
        let available = self.actions.w - action_width - theme.space.gap;
        theme.fit_chars(
            available - theme.scale_px(Self::BADGE_PADDING),
            theme.font.small,
        )
    }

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
            (label.chars().count() as f32 * cw + theme.scale_px(Self::BADGE_PADDING))
                .min(badge_budget)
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
    let (hdr, inner) = deck_frame_parts(area, theme.ui_scale());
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

    inner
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
    fn trail_highlights_the_current_location_and_preserves_parent_indices() {
        let theme = Theme::cadence_dark();
        let long_trail: Vec<String> = [
            "SCORE",
            "MATERIAL RACK Stabs",
            "SOUND RACK Lead",
            "EFFECT Chorus",
            "SOUND RACK Bass",
            "EFFECT Drive",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        let area = Rect::new(10., 40., 320., 18.);
        let mut dl = DisplayList::new(640., 200., 1.);
        let used = draw_trail_inline(&mut dl, area, &long_trail, &theme);
        assert!(used > 0. && used <= area.w);
        assert_eq!(dl.current_clip(), dl.viewport);
        let runs = &dl.base.texts;
        assert_eq!(runs.first().unwrap().text, "…");
        assert_eq!(runs.last().unwrap().text, "EFFECT Drive");
        assert!(runs.last().unwrap().bold);
        assert!(runs
            .iter()
            .any(|run| run.text == "SOUND RACK Bass" && !run.bold));
        assert!(dl
            .hits()
            .find_target(HitTarget::Chrome(ChromeHit::TrailCrumb(0)))
            .is_none());
        for (index, label) in long_trail.iter().enumerate().skip(4) {
            let run = runs.iter().find(|run| run.text == *label).unwrap();
            let [x, y] = run.rect.center();
            assert_eq!(
                dl.hit_test(x, y).unwrap().target,
                HitTarget::Chrome(ChromeHit::TrailCrumb(index))
            );
        }
        for run in runs {
            assert!(
                theme.char_width(run.size) * run.text.chars().count() as f32 <= run.rect.w + 0.5
            );
            assert!(run.rect.right() <= area.x + used);
        }

        let tight = Rect::new(10., 40., 120., 18.);
        let mut dl = DisplayList::new(640., 200., 1.);
        draw_trail_inline(
            &mut dl,
            tight,
            &["MATERIAL RACK Extremely Long Arpeggio Lead".into()],
            &theme,
        );
        assert_eq!(dl.current_clip(), dl.viewport);
        assert_eq!(dl.base.texts.len(), 1);
        let current = &dl.base.texts[0];
        assert!(current.text.ends_with('…'));
        assert!(current.rect.right() <= tight.right());
        assert!(current.bold);

        let mut dl = DisplayList::new(640., 200., 1.);
        draw_trail_inline(
            &mut dl,
            area,
            &["SCORE".into(), "MATERIAL RACK Kick".into()],
            &theme,
        );
        assert_eq!(dl.current_clip(), dl.viewport);
        assert_eq!(
            dl.text_runs()
                .map(|run| run.text.as_str())
                .collect::<Vec<_>>(),
            ["SCORE", "›", "MATERIAL RACK Kick"]
        );
    }

    #[test]
    fn footer_reserves_status_space_across_theme_scale_and_navigation_depth() {
        let mut chrome = busy_chrome_view();
        chrome.trail = vec![
            "SCORE".into(),
            "MATERIAL RACK Arp Shimmer".into(),
            "SOUND RACK Glass Arp".into(),
            "EFFECT Filter".into(),
        ];
        chrome.search_line = None;
        chrome.status =
            "Moved 16 notes from the second pass to the third pass of the selected section".into();
        chrome.selection_label = "Arp Shimmer · Placement".into();
        for base in [Theme::cadence_dark(), Theme::studio_light()] {
            for scale in [0.85, 1.0, 1.50] {
                let theme = base.with_font_tokens(crate::metrics::FontTokens::from_metrics(
                    crate::font::global_slug_atlas().metrics(false),
                    scale,
                ));
                for width in [480., 1024., 1440.] {
                    let height = crate::metrics::scaled_chrome_heights(scale, 768.).1;
                    let area = Rect::new(0., 768. - height, width, height);
                    let mut dl = DisplayList::new(width, 768., 1.);
                    draw_footer(&mut dl, area, &chrome, &theme);
                    assert_eq!(dl.current_clip(), dl.viewport);
                    let status = dl
                        .text_runs()
                        .find(|run| run.text.starts_with("Moved"))
                        .expect("visible status");
                    let current = dl
                        .hits()
                        .find_target(HitTarget::Chrome(ChromeHit::TrailCrumb(3)))
                        .expect("current crumb");
                    let palette = dl
                        .hits()
                        .find_target(HitTarget::Chrome(ChromeHit::PaletteOpen))
                        .expect("Palette action");
                    assert!(
                        current.bounds.right() < status.rect.x
                            && status.rect.right() < palette.bounds.x
                    );
                    assert!(dl
                        .hits()
                        .find_target(HitTarget::Chrome(ChromeHit::FileHubOpen))
                        .is_none());
                    assert!(dl.text_runs().all(|run| run.rect.x >= area.x
                        && run.rect.right() <= area.right() + 0.01
                        && run.rect.y >= area.y
                        && run.rect.bottom() <= area.bottom() + 0.01
                        && run.text.chars().count() as f32 * theme.char_width(run.size)
                            <= run.rect.w + 0.5));
                }
            }
        }
    }

    #[test]
    fn footer_search_preserves_the_location_and_caret_and_clears_to_selection() {
        let theme = Theme::cadence_dark();
        let mut chrome = busy_chrome_view();
        chrome.trail = vec!["SCORE".into(), "MATERIAL RACK Bass".into()];
        chrome.status.clear();
        chrome.selection_label = "Bass · Definition".into();
        chrome.search_line = None;
        let area = Rect::new(0., 160., 540., 24.);
        let mut dl = DisplayList::new(540., 184., 1.);
        draw_footer(&mut dl, area, &chrome, &theme);
        assert!(dl.text_runs().any(|run| run.text == chrome.selection_label));
        let current = HitTarget::Chrome(ChromeHit::TrailCrumb(1));
        let original = dl.hits().find_target(current).unwrap().bounds;
        chrome.search_line = Some(format!("{}tail", "é".repeat(120)));
        dl.reset(540., 184., 1.);
        draw_footer(&mut dl, area, &chrome, &theme);
        assert_eq!(dl.hits().find_target(current).unwrap().bounds, original);
        assert!(dl
            .text_runs()
            .any(|run| run.text.starts_with("/…") && run.text.ends_with("tail▏")));
        assert!(dl.text_runs().all(|run| run.text != chrome.selection_label));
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
            audio_device: cadence_app::view::AudioDeviceSummary {
                name: "MacBook Pro Speakers".into(),
                details: "48 kHz · 256 fr · 5.3 ms".into(),
                compact: "48 kHz · 256 fr".into(),
            },
            section_name: Some("Build".into()),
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
            master_peak_db: "-2.9 dB".into(),
            master_peak_left_db: " -3.7".into(),
            master_peak_right_db: " -2.9".into(),
            master_clipped: false,
            master_hot: true,
            mode_name: "STUDIO",
            mode_kind: UiModeKind::Normal,
            mode_badge_tone: ChromeModeBadgeTone::Focus,
            selection_label: "Arrange · Placements · Lead Lane · Placement 04 · Pattern Moving Lead · Rack Acid Synth · Master Bus".into(),
            search_line: None,
            status: "Copied 16 note steps (bars 1–2) to clipboard · press Cmd/Ctrl+V to paste or Shift+Click to extend".into(),
            status_alert: false,
            trail: Vec::new(),
        }
    }

    #[test]
    fn header_keeps_device_and_musical_clock_visible_at_narrow_widths() {
        let theme = Theme::cadence_dark();
        let chrome = busy_chrome_view();

        // 1. Empty header/footer areas exit early without unbalancing clips.
        let mut empty_dl = DisplayList::new(1024.0, 768.0, 1.0);
        draw_header(
            &mut empty_dl,
            Rect::new(0.0, 0.0, 0.0, 54.0),
            &chrome,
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
        let header_area = Rect::new(0.0, 0.0, 1024.0, 54.0);
        draw_header(&mut hdr_dl, header_area, &chrome, &theme);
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
            "header should render CADENCE brand mark"
        );
        assert!(
            hdr_dl
                .base
                .texts
                .iter()
                .any(|r| r.text.contains("128.0 BPM")),
            "header should render compact transport readout"
        );
        assert!(hdr_dl.base.texts.iter().any(|r| r.text.contains("4/4")));
        assert!(hdr_dl.base.texts.iter().any(|r| r.text.starts_with("DSP ")));
        assert!(hdr_dl
            .hits()
            .find_target(HitTarget::Chrome(ChromeHit::AudioDevices))
            .is_some());
    }
    #[test]
    fn active_recording_and_overruns_survive_long_titles_and_device_names() {
        use cadence_app::layout::DeckKind;
        for scale in [0.85, 1., 1.50] {
            for width in [900., 1280., 1700.] {
                let mut c = busy_chrome_view();
                c.audio_device.name =
                    "Multi-Output Device With A Very Long Studio Interface Name".into();
                c.recording_badge = Some("Recording · A very long recording filename.wav".into());
                c.recording_phase = CapturePhase::Recording;
                c.midi_recording = true;
                c.take_armed = true;
                c.audition_badge = Some("Auditioning a very long material title".into());
                c.master_clipped = true;
                c.audio_health.xrun_count = 4;
                let mut dl = DisplayList::new(width, 800., 1.);
                let metrics =
                    crate::metrics::UiMetrics::for_family(dl.viewport, scale, c.font_family);
                let theme = Theme::cadence_dark().with_font_tokens(metrics.font);
                let area = Rect::new(
                    0.,
                    0.,
                    width,
                    crate::metrics::scaled_chrome_heights(scale, 800.).0,
                );
                draw_header(&mut dl, area, &c, &theme);
                for hit in [
                    ChromeHit::AudioDevices,
                    ChromeHit::SongPropsOpen,
                    ChromeHit::ClipClear,
                    ChromeHit::RecordBadge(DeckKind::Sample),
                    ChromeHit::RecordBadge(DeckKind::Take),
                    ChromeHit::RecordBadge(DeckKind::Midi),
                    ChromeHit::AuditionBadge,
                ] {
                    assert!(
                        dl.hits().find_target(HitTarget::Chrome(hit)).is_some(),
                        "{hit:?} at {width} / {scale}"
                    );
                }
                let texts = dl.text_runs().collect::<Vec<_>>();
                for (i, run) in texts.iter().enumerate() {
                    assert!(
                        run.rect.x >= 0.
                            && run.rect.right() <= width + 0.01
                            && run.rect.bottom() <= area.bottom() + 0.01
                    );
                    for other in &texts[..i] {
                        assert!(
                            run.rect.right() <= other.rect.x + 0.01
                                || other.rect.right() <= run.rect.x + 0.01
                                || run.rect.bottom() <= other.rect.y + 0.01
                                || other.rect.bottom() <= run.rect.y + 0.01,
                            "overlap {:?} / {:?} at {width} and {scale}",
                            run.text,
                            other.text
                        );
                    }
                }
                for label in ["DSP", "XRUN", "CLIP"] {
                    assert!(
                        texts.iter().any(|run| run.text.contains(label)),
                        "missing {label}"
                    );
                }
            }
        }
    }
}
