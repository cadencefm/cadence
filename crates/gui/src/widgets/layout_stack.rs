//! Immediate-mode layout primitives (`HStack`, `VStack`, `Dock`, `SheddingRow`,
//! and `CardShell`) shared across chrome bars, decks, and overlays.
//!
//! Zero external dependencies, deterministic logical-pixel math, and zero state retention.

use crate::display::{DisplayList, QuadStyle, Rect};
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{draw_glass_top_sheen, draw_vertical_scrollbar_f32};

/// Left-to-right horizontal layout cursor consuming a [`Rect`].
#[derive(Clone, Copy, Debug)]
pub struct HStack {
    bounds: Rect,
    cursor_x: f32,
    gap: f32,
}

impl HStack {
    #[inline]
    pub const fn new(bounds: Rect, gap: f32) -> Self {
        Self {
            bounds,
            cursor_x: bounds.x,
            gap,
        }
    }

    #[inline]
    pub const fn bounds(&self) -> Rect {
        self.bounds
    }

    #[inline]
    pub const fn width(&self) -> f32 {
        self.bounds.w
    }

    #[inline]
    pub fn remaining(&self) -> f32 {
        (self.bounds.right() - self.cursor_x).max(0.0)
    }

    #[inline]
    pub fn cursor_x(&self) -> f32 {
        self.cursor_x
    }

    #[inline]
    pub fn fits(&self, width: f32) -> bool {
        self.cursor_x + width <= self.bounds.right() + 0.5
    }

    /// Consume `width` pixels horizontally (advancing by `width + self.gap`), vertically centered
    /// to `height` (`<= bounds.h`).
    #[inline]
    pub fn take(&mut self, width: f32, height: f32) -> Rect {
        let w = width.max(0.0);
        let h = height.clamp(0.0, self.bounds.h);
        let y = self.bounds.y + (self.bounds.h - h) * 0.5;
        let r = Rect::new(self.cursor_x, y, w, h);
        self.cursor_x += w + self.gap;
        r
    }

    /// Consume `width` pixels spanning the full height of the stack, advancing by `width + gap`.
    #[inline]
    pub fn take_full(&mut self, width: f32) -> Rect {
        self.take(width, self.bounds.h)
    }

    /// Advance the horizontal cursor by `px` without allocating a child rect.
    #[inline]
    pub fn spacer(&mut self, px: f32) {
        self.cursor_x += px;
    }

    /// Consume all remaining horizontal space.
    #[inline]
    pub fn take_remaining(&mut self, height: f32) -> Rect {
        let rem = self.remaining();
        let h = height.clamp(0.0, self.bounds.h);
        let y = self.bounds.y + (self.bounds.h - h) * 0.5;
        let r = Rect::new(self.cursor_x, y, rem, h);
        self.cursor_x = self.bounds.right();
        r
    }
}

/// Top-to-bottom vertical layout cursor consuming a [`Rect`].
#[derive(Clone, Copy, Debug)]
pub struct VStack {
    bounds: Rect,
    cursor_y: f32,
    gap: f32,
}

impl VStack {
    #[inline]
    pub const fn new(bounds: Rect, gap: f32) -> Self {
        Self {
            bounds,
            cursor_y: bounds.y,
            gap,
        }
    }

    #[inline]
    pub const fn bounds(&self) -> Rect {
        self.bounds
    }

    #[inline]
    pub const fn width(&self) -> f32 {
        self.bounds.w
    }

    #[inline]
    pub fn remaining(&self) -> f32 {
        (self.bounds.bottom() - self.cursor_y).max(0.0)
    }

    #[inline]
    pub fn cursor_y(&self) -> f32 {
        self.cursor_y
    }

    #[inline]
    pub fn fits(&self, height: f32) -> bool {
        self.cursor_y + height <= self.bounds.bottom() + 0.5
    }

    /// Consume `height` pixels vertically, returning a full-width strip and advancing by `height + gap`.
    #[inline]
    pub fn take(&mut self, height: f32) -> Rect {
        let h = height.max(0.0).min(self.remaining());
        let r = Rect::new(self.bounds.x, self.cursor_y, self.bounds.w, h);
        self.cursor_y += h + self.gap;
        r
    }

    /// Advance the vertical cursor by `px`.
    #[inline]
    pub fn spacer(&mut self, px: f32) {
        self.cursor_y += px;
    }

    /// Consume all remaining vertical space.
    #[inline]
    pub fn take_remaining(&mut self) -> Rect {
        let rem = self.remaining();
        let r = Rect::new(self.bounds.x, self.cursor_y, self.bounds.w, rem);
        self.cursor_y = self.bounds.bottom();
        r
    }
}

/// Edge-docking layout builder splitting panels from top, bottom, left, and right edges.
#[derive(Clone, Copy, Debug)]
pub struct Dock {
    rem: Rect,
}

impl Dock {
    #[inline]
    pub const fn new(bounds: Rect) -> Self {
        Self { rem: bounds }
    }

    #[inline]
    pub fn top(&mut self, height: f32) -> Rect {
        let (strip, rest) = self.rem.split_top(height);
        self.rem = rest;
        strip
    }

    #[inline]
    pub fn bottom(&mut self, height: f32) -> Rect {
        let (rest, strip) = self.rem.split_bottom(height);
        self.rem = rest;
        strip
    }

    #[inline]
    pub fn left(&mut self, width: f32) -> Rect {
        let (strip, rest) = self.rem.split_left(width);
        self.rem = rest;
        strip
    }

    #[inline]
    pub fn right(&mut self, width: f32) -> Rect {
        let (rest, strip) = self.rem.split_right(width);
        self.rem = rest;
        strip
    }

    #[inline]
    pub const fn center(&self) -> Rect {
        self.rem
    }
}

/// Action taken by [`SheddingRow::solve`] when horizontal width exceeds the available budget.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShedRule {
    /// Hide this optional slot completely (reclaiming its width + gap).
    Hide { slot: usize },
    /// Shrink a flexible slot down to `min_w` before hiding lower-priority slots.
    Shrink { slot: usize, min_w: f32 },
}

/// Declarative priority-ordered horizontal slot budget solver for chrome bars & toolbars.
///
/// Slots start at their preferred widths and shed/shrink strictly in rule order until
/// total width `<= budget`, preventing layout jitter when values tick inside fixed templates.
#[derive(Clone, Debug)]
pub struct SheddingRow {
    widths: Vec<f32>,
    visible: Vec<bool>,
    gaps: Vec<f32>,
    fixed_overhead: f32,
}

impl SheddingRow {
    /// Create a solver for `slots` `(preferred_width, initially_visible, leading_gap_when_visible)`
    /// plus `fixed_overhead` (island padding, inter-island gaps, etc.).
    pub fn new(slots: &[(f32, bool, f32)], fixed_overhead: f32) -> Self {
        Self {
            widths: slots.iter().map(|&(w, _, _)| w.max(0.0)).collect(),
            visible: slots.iter().map(|&(_, v, _)| v).collect(),
            gaps: slots.iter().map(|&(_, _, g)| g.max(0.0)).collect(),
            fixed_overhead: fixed_overhead.max(0.0),
        }
    }

    /// Total horizontal width currently required by all visible slots + fixed overhead.
    pub fn total_width(&self) -> f32 {
        let mut total = self.fixed_overhead;
        for i in 0..self.widths.len() {
            if self.visible[i] {
                total += self.widths[i] + self.gaps[i];
            }
        }
        total
    }

    /// Apply `rules` in strict priority order until `total_width() <= budget`.
    pub fn solve(&mut self, budget: f32, rules: &[ShedRule]) {
        for &rule in rules {
            let excess = self.total_width() - budget;
            if excess <= 0.0 {
                break;
            }
            match rule {
                ShedRule::Hide { slot } => {
                    if let Some(vis) = self.visible.get_mut(slot) {
                        *vis = false;
                    }
                }
                ShedRule::Shrink { slot, min_w } => {
                    if self.visible.get(slot).copied().unwrap_or(false) {
                        let cur = self.widths[slot];
                        if cur > min_w {
                            self.widths[slot] = (cur - excess).max(min_w);
                        }
                    }
                }
            }
        }
    }

    #[inline]
    pub fn is_visible(&self, slot: usize) -> bool {
        self.visible.get(slot).copied().unwrap_or(false)
    }

    #[inline]
    pub fn width(&self, slot: usize) -> f32 {
        if self.is_visible(slot) {
            self.widths[slot]
        } else {
            0.0
        }
    }
}

/// Reusable floating glass card container (shadow + 2-stop vertical glass gradient +
/// subtle top-edge specular sheen + crisp hairline border).
#[derive(Clone, Copy, Debug)]
pub struct CardShell {
    pub radius: f32,
    pub opacity: f32,
    pub pad_x: f32,
    pub pad_y: f32,
    pub shadow_offset_y: f32,
    pub shadow_expand: f32,
    pub shadow_alpha: f32,
    pub border_override: Option<Color>,
    pub sheen_inset_x: f32,
}

impl CardShell {
    /// Floating glass stage card (modal overlays, floating HUDs, popovers).
    #[inline]
    pub const fn stage_glass(radius: f32, pad_x: f32, pad_y: f32) -> Self {
        Self {
            radius,
            opacity: 0.96,
            pad_x,
            pad_y,
            shadow_offset_y: 5.0,
            shadow_expand: 2.0,
            shadow_alpha: 0.28,
            border_override: None,
            sheen_inset_x: 12.0,
        }
    }

    #[inline]
    pub const fn with_border(mut self, border: Color) -> Self {
        self.border_override = Some(border);
        self
    }

    /// Draw the card frame into `dl` and return the inner padded content [`Rect`].
    pub fn draw(&self, dl: &mut DisplayList, rect: Rect, theme: &Theme) -> Rect {
        self.draw_surface(dl, rect, theme, theme.glass_surface(self.opacity))
    }

    pub fn draw_sheet(&self, dl: &mut DisplayList, rect: Rect, theme: &Theme) -> Rect {
        self.draw_surface(dl, rect, theme, theme.sheet_surface())
    }

    fn draw_surface(
        &self,
        dl: &mut DisplayList,
        rect: Rect,
        theme: &Theme,
        surface: (Color, Color, Color),
    ) -> Rect {
        if rect.is_empty() {
            return Rect::ZERO;
        }
        let shadow = Rect::new(
            rect.x - self.shadow_expand,
            rect.y + self.shadow_offset_y,
            rect.w + self.shadow_expand * 2.0,
            rect.h + self.shadow_expand * 0.5,
        );
        dl.rounded(
            shadow,
            theme.scrim(self.shadow_alpha),
            self.radius + self.shadow_expand,
        );

        let (glass_top, glass_bot, glass_border) = surface;
        dl.quad_full(
            rect,
            QuadStyle::gradient(glass_top, glass_bot)
                .with_radius(self.radius)
                .with_border(
                    self.border_override.unwrap_or(glass_border),
                    theme.stroke.hairline,
                ),
        );
        draw_glass_top_sheen(dl, rect, self.sheen_inset_x, theme.glass.highlight);
        rect.inset(self.pad_x, self.pad_y)
    }
}

/// Entry laid out by [`layout_grouped_rows`] or [`layout_grouped_rows_custom`] for grouped vertical lists.
pub enum GroupedListItem<'a, T, G = &'static str> {
    Header(G),
    Row(usize, &'a T),
}

/// Laid-out grouped vertical list with clamped scroll offset and total content height.
pub struct GroupedListLayout<'a, T, G = &'static str> {
    pub items: Vec<(f32, f32, GroupedListItem<'a, T, G>)>,
    pub scroll_y: f32,
    pub content_h: f32,
}

/// Compute a clamped vertical scroll offset that keeps `[selected_top, selected_bottom]` centered
/// or cleanly inside `viewport_h`.
#[inline]
pub fn compute_grouped_scroll_y(
    content_h: f32,
    viewport_h: f32,
    selected_top: f32,
    selected_bottom: f32,
) -> (f32, f32) {
    let max_scroll = (content_h - viewport_h).max(0.0);
    let scroll_y = if max_scroll <= 0.0 {
        0.0
    } else {
        let desired =
            ((selected_top + selected_bottom) * 0.5 - viewport_h * 0.5).clamp(0.0, max_scroll);
        if selected_bottom - desired > viewport_h {
            (selected_bottom - viewport_h + 4.0).clamp(0.0, max_scroll)
        } else if selected_top < desired {
            selected_top.clamp(0.0, max_scroll)
        } else {
            desired
        }
    };
    (scroll_y, max_scroll)
}

/// Draw a slim proportional vertical scrollbar at the right edge of `body` when `max_scroll > 0.5`.
pub fn draw_vertical_scrollbar(
    dl: &mut DisplayList,
    body: Rect,
    scrollbar_w: f32,
    content_h: f32,
    scroll_y: f32,
    max_scroll: f32,
    theme: &Theme,
) {
    if max_scroll <= 0.5 || scrollbar_w <= 0.0 || content_h <= 0.0 {
        return;
    }
    let track = Rect::new(body.right() - scrollbar_w, body.y, scrollbar_w, body.h);
    let _ = draw_vertical_scrollbar_f32(
        dl,
        track,
        scroll_y,
        body.h,
        content_h,
        theme.dimmed(theme.accent.focus, theme.opacity.subdued),
        theme,
    );
}

/// Lay out a grouped vertical list with explicit `(header_h, header_after_gap, row_h, row_gap, group_gap)`
/// metrics and compute a clamped scroll offset keeping the selected row and its group header in view.
#[allow(clippy::too_many_arguments)]
pub fn layout_grouped_rows_custom<'a, T, G: Copy + PartialEq>(
    rows: &'a [T],
    top_pad: f32,
    viewport_h: f32,
    header_h: f32,
    header_after_gap: f32,
    row_h: f32,
    row_gap: f32,
    group_gap: f32,
    group_of: impl Fn(&T) -> G,
    selected_of: impl Fn(&T) -> bool,
) -> GroupedListLayout<'a, T, G> {
    layout_grouped_rows_custom_with_scroll(
        rows,
        top_pad,
        viewport_h,
        header_h,
        header_after_gap,
        row_h,
        row_gap,
        group_gap,
        None,
        group_of,
        selected_of,
    )
}

/// Lay out a grouped vertical list with an optional independent pointer `scroll_row_override`
/// (allowing wheel/trackpad scrolling without mutating the selected cursor row).
#[allow(clippy::too_many_arguments)]
pub fn layout_grouped_rows_custom_with_scroll<'a, T, G: Copy + PartialEq>(
    rows: &'a [T],
    top_pad: f32,
    viewport_h: f32,
    header_h: f32,
    header_after_gap: f32,
    row_h: f32,
    row_gap: f32,
    group_gap: f32,
    scroll_row_override: Option<usize>,
    group_of: impl Fn(&T) -> G,
    selected_of: impl Fn(&T) -> bool,
) -> GroupedListLayout<'a, T, G> {
    let row_stride = row_h + row_gap;
    let mut items = Vec::with_capacity(rows.len() + 6);
    let mut cursor_y = top_pad;
    let mut selected_top = 0.0_f32;
    let mut selected_bottom = row_stride;
    let mut override_top: Option<f32> = None;
    let clamped_override = scroll_row_override.map(|r| r.min(rows.len().saturating_sub(1)));
    let mut last_group: Option<G> = None;
    for (row_idx, row) in rows.iter().enumerate() {
        let mut group_top = cursor_y;
        let group = group_of(row);
        let is_group_start = last_group != Some(group);
        if is_group_start {
            if last_group.is_some() {
                cursor_y += group_gap;
            }
            group_top = cursor_y;
            items.push((cursor_y, header_h, GroupedListItem::Header(group)));
            cursor_y += header_h + header_after_gap;
            last_group = Some(group);
        }
        let anchor_top = if is_group_start { group_top } else { cursor_y };
        if selected_of(row) {
            selected_top = anchor_top;
            selected_bottom = cursor_y + row_h;
        }
        if clamped_override == Some(row_idx) {
            override_top = Some(anchor_top);
        }
        items.push((cursor_y, row_h, GroupedListItem::Row(row_idx, row)));
        cursor_y += row_stride;
    }
    let content_h = cursor_y;
    let scroll_y = if let Some(top) = override_top {
        let max_scroll = (content_h - viewport_h).max(0.0);
        top.clamp(0.0, max_scroll)
    } else {
        compute_grouped_scroll_y(content_h, viewport_h, selected_top, selected_bottom).0
    };
    GroupedListLayout {
        items,
        scroll_y,
        content_h,
    }
}

/// Lay out a grouped vertical list of `ui_scale`-calibrated modal rows and group headers.
pub fn layout_grouped_rows<'a, T>(
    rows: &'a [T],
    top_pad: f32,
    viewport_h: f32,
    ui_scale: f32,
    group_of: impl Fn(&T) -> &'static str,
    selected_of: impl Fn(&T) -> bool,
) -> GroupedListLayout<'a, T> {
    layout_grouped_rows_with_scroll(
        rows,
        top_pad,
        viewport_h,
        ui_scale,
        None,
        group_of,
        selected_of,
    )
}

/// Lay out a grouped vertical list of `ui_scale`-calibrated modal rows with an optional
/// independent pointer `scroll_row_override`.
pub fn layout_grouped_rows_with_scroll<'a, T>(
    rows: &'a [T],
    top_pad: f32,
    viewport_h: f32,
    ui_scale: f32,
    scroll_row_override: Option<usize>,
    group_of: impl Fn(&T) -> &'static str,
    selected_of: impl Fn(&T) -> bool,
) -> GroupedListLayout<'a, T> {
    let s = crate::metrics::sanitize_ui_scale(ui_scale);
    let group_gap = (6.0 * s).round().max(4.0);
    let header_h = (18.0 * s).round().max(16.0);
    let row_h = (42.0 * s).round().max(36.0);
    let row_gap = (4.0 * s).round().max(3.0);
    layout_grouped_rows_custom_with_scroll(
        rows,
        top_pad,
        viewport_h,
        header_h,
        0.0,
        row_h,
        row_gap,
        group_gap,
        scroll_row_override,
        group_of,
        selected_of,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hstack_vstack_and_dock_partition_cleanly_without_overlap() {
        let root = Rect::new(0.0, 0.0, 400.0, 200.0);
        let mut dock = Dock::new(root);
        let top = dock.top(32.0);
        let bot = dock.bottom(24.0);
        let left = dock.left(100.0);
        let center = dock.center();
        assert_eq!(top, Rect::new(0.0, 0.0, 400.0, 32.0));
        assert_eq!(bot, Rect::new(0.0, 176.0, 400.0, 24.0));
        assert_eq!(left, Rect::new(0.0, 32.0, 100.0, 144.0));
        assert_eq!(center, Rect::new(100.0, 32.0, 300.0, 144.0));

        let mut row = HStack::new(top, 6.0);
        let a = row.take(50.0, 20.0);
        let b = row.take(80.0, 20.0);
        assert_eq!(a, Rect::new(0.0, 6.0, 50.0, 20.0));
        assert_eq!(b, Rect::new(56.0, 6.0, 80.0, 20.0));

        let mut col = VStack::new(center, 4.0);
        let r0 = col.take(40.0);
        let r1 = col.take_remaining();
        assert_eq!(r0, Rect::new(100.0, 32.0, 300.0, 40.0));
        assert_eq!(r1, Rect::new(100.0, 76.0, 300.0, 100.0));
    }

    #[test]
    fn shedding_row_shrinks_and_hides_in_strict_priority_order() {
        let mut row = SheddingRow::new(
            &[(100.0, true, 0.0), (120.0, true, 6.0), (50.0, true, 6.0)],
            10.0,
        );
        assert_eq!(row.total_width(), 292.0);
        row.solve(
            200.0,
            &[
                ShedRule::Hide { slot: 2 },
                ShedRule::Shrink {
                    slot: 1,
                    min_w: 60.0,
                },
                ShedRule::Hide { slot: 1 },
            ],
        );
        assert!(!row.is_visible(2), "slot 2 should hide first");
        assert!(row.is_visible(1), "slot 1 should shrink instead of hiding");
        assert!((row.width(1) - 84.0).abs() < 1e-3);
        assert!(row.total_width() <= 200.0 + 1e-3);
    }

    #[test]
    fn card_shell_stage_glass_emits_shadow_gradient_and_sheen() {
        let theme = Theme::cadence_dark();
        let mut dl = DisplayList::new(600.0, 400.0, 1.0);
        let inner = CardShell::stage_glass(8.0, 12.0, 10.0).draw(
            &mut dl,
            Rect::new(40.0, 40.0, 320.0, 200.0),
            &theme,
        );
        assert_eq!(inner, Rect::new(52.0, 50.0, 296.0, 180.0));
        assert_eq!(dl.base.quads.len(), 3);
        assert_eq!(dl.clip_depth(), 1);
    }
}
