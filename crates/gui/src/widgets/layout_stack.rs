//! Immediate-mode layout primitives (`HStack`, `VStack`, `Dock`, `SheddingRow`,
//! and `CardShell`) shared across chrome bars, decks, and overlays.
//!
//! Zero external dependencies, deterministic logical-pixel math, and zero state retention.

use crate::display::{DisplayList, QuadStyle, Rect};
use crate::theme::{Color, Theme};
use crate::widgets::primitives::draw_glass_top_sheen;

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

    /// Consume `width` pixels with an explicit custom trailing gap instead of `self.gap`.
    #[inline]
    pub fn take_with_gap(&mut self, width: f32, height: f32, trailing_gap: f32) -> Rect {
        let w = width.max(0.0);
        let h = height.clamp(0.0, self.bounds.h);
        let y = self.bounds.y + (self.bounds.h - h) * 0.5;
        let r = Rect::new(self.cursor_x, y, w, h);
        self.cursor_x += w + trailing_gap;
        r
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

    /// Sum widths + leading gaps for an explicit subset of slot indices plus `base_pad`.
    pub fn group_width(&self, indices: &[usize], base_pad: f32) -> f32 {
        let mut total = base_pad;
        for &idx in indices {
            if self.visible.get(idx).copied().unwrap_or(false) {
                total += self.widths[idx] + self.gaps[idx];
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

    /// Floating pill-ended glass island (chrome islands, floating badges).
    #[inline]
    pub fn capsule(rect_h: f32, opacity: f32) -> Self {
        Self {
            radius: rect_h * 0.5,
            opacity,
            pad_x: 7.0,
            pad_y: 0.0,
            shadow_offset_y: 2.0,
            shadow_expand: 0.5,
            shadow_alpha: 0.22,
            border_override: None,
            sheen_inset_x: (rect_h * 0.45).max(8.0),
        }
    }

    #[inline]
    pub const fn with_border(mut self, border: Color) -> Self {
        self.border_override = Some(border);
        self
    }

    /// Draw the card frame into `dl` and return the inner padded content [`Rect`].
    pub fn draw(&self, dl: &mut DisplayList, rect: Rect, theme: &Theme) -> Rect {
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

        let (glass_top, glass_bot, glass_border) = theme.glass_surface(self.opacity);
        dl.quad_full(
            rect,
            QuadStyle::gradient(glass_top, glass_bot)
                .with_radius(self.radius)
                .with_border(self.border_override.unwrap_or(glass_border), 1.0),
        );
        draw_glass_top_sheen(dl, rect, self.sheen_inset_x, theme.glass.highlight);
        rect.inset(self.pad_x, self.pad_y)
    }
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
