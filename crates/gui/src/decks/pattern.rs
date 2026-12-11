//! GPU Pattern deck: zoomable Notes piano roll + velocity sub-lane, glowing Rhythm step pads,
//! antialiased GPU Values curves with breakpoint diamonds, Derived source chips, and smooth
//! color-coded multi-use playheads.
use crate::chrome::{draw_deck_frame, DeckFrameSpec};
use crate::display::{trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitTarget, PatternHit};
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{
    draw_dashed_rect_outline, draw_dashed_segment, draw_glass_top_sheen, eval_cubic_bezier,
};
use crate::widgets::rotary_dial::{draw_rotary_dial, RotaryDialSpec};
use cadence_app::layout::TileId;
use cadence_app::view::{
    midi_note_str_in_key, ComposeContinuationView, GhostNoteView, MaterialTreeItem,
    MaterialTreeRole, MaterialTreeView, PatternContentView, PatternDeckView, PatternPlayhead,
    PlaybackUse, SourcePreviewKind, TransformStageView, TransformUpstreamPreview, UiModeKind,
    ValueUnit,
};
use std::f32::consts::TAU;

/// Shared Piano Roll pitch-row layout calculator composed by both `decks/pattern.rs` rendering
/// and `pointer.rs` coordinate hit-testing (`pattern_midi_at_y`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PianoRollPitchLayout {
    pub lo: u8,
    pub hi: u8,
    pub rows: usize,
    pub top_row: usize,
    pub grid_y: f32,
    pub grid_h: f32,
    pub row_h: f32,
}

impl PianoRollPitchLayout {
    pub fn from_view(
        bounds: Rect,
        view: &PatternDeckView,
        v_zoom: f32,
        pitch_scroll: isize,
    ) -> Option<Self> {
        let PatternContentView::Notes {
            steps, pitch_range, ..
        } = &view.content
        else {
            return None;
        };
        let focused_midi = if view.pitch_viewport_locked {
            None
        } else {
            steps.iter().find(|s| s.selected && s.active).map(|s| {
                s.voices
                    .iter()
                    .find(|v| v.selected)
                    .map_or(s.midi, |v| v.midi)
            })
        };
        Some(Self::new(
            *pitch_range,
            bounds,
            v_zoom,
            focused_midi,
            pitch_scroll,
        ))
    }

    pub fn new(
        pitch_range: (u8, u8),
        grid: Rect,
        v_zoom: f32,
        focused_midi: Option<u8>,
        pitch_scroll: isize,
    ) -> Self {
        let (mut lo, mut hi) = pitch_range;
        let rows = (hi.saturating_sub(lo) as usize + 1).max(1);
        let vz = if v_zoom.is_finite() && v_zoom > 0.0 {
            v_zoom.clamp(0.5, 2.5)
        } else {
            1.0
        };
        let grid_h = grid.h.max(1.0);
        let base_row_h = (grid_h / rows as f32).max(5.0);
        let row_h = if (vz - 1.0).abs() <= 1e-4 {
            base_row_h
        } else {
            (base_row_h * vz).clamp(5.0, 48.0)
        };
        let visible_rows = (grid_h / row_h).floor().max(1.0) as usize;
        let max_top = rows.saturating_sub(visible_rows);
        let base_top = if max_top == 0 {
            0
        } else if pitch_scroll != 0 {
            max_top / 2
        } else if let Some(fm) = focused_midi {
            let focus_row = hi.saturating_sub(fm.clamp(lo, hi)) as usize;
            focus_row.saturating_sub(visible_rows / 2).min(max_top)
        } else {
            max_top / 2
        };
        let raw_top = base_top as isize + pitch_scroll;
        let top_row = if raw_top < 0 {
            let shift_up = ((-raw_top) as usize).min((127_u8.saturating_sub(hi)) as usize) as u8;
            lo = lo.saturating_add(shift_up);
            hi = hi.saturating_add(shift_up);
            0
        } else if raw_top > max_top as isize {
            let shift_down = ((raw_top - max_top as isize) as usize).min(lo as usize) as u8;
            lo = lo.saturating_sub(shift_down);
            hi = hi.saturating_sub(shift_down);
            max_top
        } else {
            raw_top as usize
        };
        Self {
            lo,
            hi,
            rows,
            top_row,
            grid_y: grid.y,
            grid_h,
            row_h,
        }
    }

    #[inline]
    pub fn y_for_row(&self, r_idx: usize) -> f32 {
        self.grid_y + (r_idx as f32 - self.top_row as f32) * self.row_h
    }

    #[inline]
    pub fn y_for_midi(&self, midi: u8) -> f32 {
        let r_idx = self.hi.saturating_sub(midi) as usize;
        self.y_for_row(r_idx)
    }

    #[inline]
    pub fn midi_at_y(&self, y: f32) -> u8 {
        let rel_y = (y - self.grid_y).clamp(0.0, (self.grid_h - 1e-3).max(0.0));
        let row_offset = (rel_y / self.row_h.max(1.0)).floor().max(0.0) as usize;
        let r_idx = (self.top_row + row_offset).min(self.rows.saturating_sub(1));
        self.hi.saturating_sub(r_idx as u8).max(self.lo)
    }
}

#[cfg(test)]
pub(crate) fn draw_pattern(
    dl: &mut DisplayList,
    area: Rect,
    view: &PatternDeckView,
    mode: UiModeKind,
    theme: &Theme,
) {
    draw_pattern_with_zoom_and_scroll(dl, area, view, TileId(1), true, 1.0, 0, mode, theme);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_pattern_with_zoom_and_scroll(
    dl: &mut DisplayList,
    area: Rect,
    view: &PatternDeckView,
    tile_id: TileId,
    show_tree: bool,
    v_zoom: f32,
    pitch_scroll: isize,
    mode: UiModeKind,
    theme: &Theme,
) {
    let v_zoom = if v_zoom.is_finite() {
        v_zoom.clamp(0.5, 2.5)
    } else {
        1.0
    };
    let accent = if view.bypassed {
        theme.badges.bypass
    } else {
        view.node_id
            .map_or(theme.accent.focus, |id| theme.track_color(id as usize))
    };
    let badge = if view.empty {
        String::new()
    } else {
        let ptr_tag = if view.pointer_count >= 2 {
            format!(" · ×{}", view.pointer_count)
        } else {
            String::new()
        };
        let byp_tag = if view.bypassed { " · BYP" } else { "" };
        let v_tag = if (v_zoom - 1.0).abs() > 0.02 {
            format!(" · V {:.0}%", v_zoom * 100.0)
        } else {
            String::new()
        };
        format!(
            "{} · {}{ptr_tag}{byp_tag} · {} steps · zoom {:.0}%{v_tag} · {}",
            view.kind_label,
            view.scope_label,
            view.period,
            view.zoom * 100.0,
            view.playback_status
        )
    };
    let inner = draw_deck_frame(
        dl,
        area,
        &DeckFrameSpec {
            title: &view.name,
            right_badge: if badge.is_empty() { None } else { Some(&badge) },
            accent,
            focused: view.focused,
            mode,
        },
        theme,
    );
    if inner.w < 120.0 || inner.h < 48.0 {
        return;
    }
    dl.with_clip(inner, |dl| {
        if view.empty {
            let prompt = inner.inset(12.0, 12.0);
            if !prompt.is_empty() {
                let pill_h = theme.scale_px(22.0).clamp(20.0, prompt.h);
                let pill_w = theme.scale_px(110.0).min(prompt.w);
                let pill = Rect::new(prompt.x, prompt.y, pill_w, pill_h);
                let (pbg, pbdr, pfg) = theme.pill_colors(theme.accent.focus, true);
                dl.panel(pill, pbg, pbdr, theme.radii.pill, 1.1, 0.14);
                dl.text(
                    pill,
                    "+ New Material",
                    theme.font.small,
                    true,
                    pfg,
                    TextAlign::Center,
                );
                dl.push_hit_rect(
                    pill,
                    HitTarget::Pattern(PatternHit::NewMaterialButton { tile: tile_id }),
                );
                let text_x = pill.right() + 10.0;
                if text_x < prompt.right() {
                    dl.text(
                        Rect::new(text_x, prompt.y, prompt.right() - text_x, pill_h),
                        "No pattern selected  ·  Click + New Material or double-click a lane",
                        theme.font.body,
                        false,
                        theme.text.muted,
                        TextAlign::Left,
                    );
                }
            }
            return;
        }

        let mut content_area = inner;

        // Collapsible `Material Tree` left rail (shows Upstream -> Active -> Branches + `+ New` / `+ Branch`).
        let show_rail = show_tree
            && view.material_tree.is_some()
            && content_area.w >= theme.scale_px(440.0)
            && content_area.h >= theme.scale_px(136.0);
        let will_show_transform_upstream =
            view.transform_stage.is_some() && content_area.h >= theme.scale_px(210.0);
        if show_rail {
            if let Some(tree) = &view.material_tree {
                let rail_w = (content_area.w * 0.24)
                    .clamp(theme.scale_px(164.0), theme.scale_px(224.0))
                    .min(content_area.w * 0.38);
                let rail_rect = Rect::new(content_area.x, content_area.y, rail_w, content_area.h);
                content_area = Rect::new(
                    content_area.x + rail_w + 6.0,
                    content_area.y,
                    (content_area.w - rail_w - 6.0).max(0.0),
                    content_area.h,
                );
                draw_material_tree_rail(dl, rail_rect, tile_id, tree, view.focused, accent, theme);
            }
        } else if let Some(active_id) = view.node_id {
            if content_area.w >= 240.0 && content_area.h >= 116.0 {
                let bar_h = theme.scale_px(24.0).clamp(20.0, 32.0);
                let (bar, rest) = content_area.split_top(bar_h);
                content_area = rest;
                draw_collapsed_tree_bar(
                    dl,
                    bar,
                    tile_id,
                    active_id,
                    view,
                    will_show_transform_upstream,
                    theme,
                );
            }
        }

        // Transform Split View: Upstream Source mini-roll above + live rotary Transform controls below.
        let mut transform_controls_rect: Option<Rect> = None;
        if let Some(stage) = &view.transform_stage {
            if content_area.h >= theme.scale_px(200.0) {
                let up_h =
                    (content_area.h * 0.23).clamp(theme.scale_px(58.0), theme.scale_px(96.0));
                let (up_area, rest) = content_area.split_top(up_h);
                let (_, rest) = rest.split_top(4.0);
                content_area = rest;
                draw_transform_upstream_strip(dl, up_area, stage, view, theme);
            }
            if content_area.h >= theme.scale_px(156.0)
                && (stage.is_apply || !stage.controls.is_empty())
            {
                let ctrl_h = theme.scale_px(66.0).clamp(54.0, 88.0);
                let (rest, ctrl_area) = content_area.split_bottom(ctrl_h);
                let (rest, _) = rest.split_bottom(4.0);
                content_area = rest;
                transform_controls_rect = Some(ctrl_area);
            }
        } else if !show_rail
            && !view.sources.is_empty()
            && !view.source_previews.is_empty()
            && content_area.h >= 180.0
        {
            // Compact source preview strips when viewing non-Apply/non-Variation derived nodes without rail.
            let strip_h = theme.scale_px(22.0).clamp(18.0, 28.0);
            let total_h =
                (view.source_previews.len() as f32 * strip_h + 4.0).min(content_area.h * 0.28);
            let (preview_area, rest) = content_area.split_top(total_h);
            content_area = rest;
            draw_compact_source_previews(dl, preview_area, &view.source_previews, strip_h, theme);
        }

        // Downstream consumer chips strip when viewing a Values pattern driving Macros/Mods/P-locks/Filter Env.
        if !view.consumers.is_empty() && content_area.h >= 96.0 {
            let (cons_row, rest) = content_area.split_top(24.0);
            content_area = rest;
            dl.text(
                Rect::new(cons_row.x, cons_row.y, 58.0, cons_row.h),
                "DRIVES:",
                theme.font.small - 0.5,
                true,
                theme.accent.modulation,
                TextAlign::Left,
            );
            let hint_w = if cons_row.w >= 340.0 { 92.0 } else { 0.0 };
            let chips_right = cons_row.right() - hint_w;
            let mut cx = cons_row.x + 60.0;
            let cw = theme.char_width(theme.font.small - 0.5);
            let (cbg, cborder, cfg) = theme.pill_colors(theme.accent.modulation, false);
            for (idx, chip) in view.consumers.iter().enumerate() {
                let max_w = (chips_right - cx - 4.0).min(216.0);
                if max_w < 54.0 {
                    let rem = view.consumers.len() - idx;
                    let more = format!("+{rem}");
                    let mw = (more.len() as f32 * cw + 10.0).min((chips_right - cx).max(0.0));
                    if mw >= 24.0 {
                        dl.text(
                            Rect::new(cx, cons_row.y, mw, cons_row.h),
                            more,
                            theme.font.small - 1.0,
                            true,
                            theme.text.muted,
                            TextAlign::Left,
                        );
                    }
                    break;
                }
                let w = (chip.label.chars().count() as f32 * cw + 14.0).min(max_w);
                let r = Rect::new(cx, cons_row.y + 2.0, w, cons_row.h - 4.0);
                dl.panel(r, cbg, cborder, theme.radii.badge, 1.0, 0.08);
                let max_c = ((r.w - 10.0) / cw).max(4.0) as usize;
                dl.text(
                    r.inset(5.0, 0.0),
                    trim_label(&chip.label, max_c),
                    theme.font.small - 0.5,
                    true,
                    cfg,
                    TextAlign::Left,
                );
                cx += w + 6.0;
            }
            if hint_w > 0.0 {
                dl.text(
                    Rect::new(chips_right, cons_row.y, hint_w, cons_row.h),
                    "e jump/edit",
                    theme.font.small - 1.0,
                    false,
                    theme.text.muted,
                    TextAlign::Right,
                );
            }
        }

        match &view.content {
            PatternContentView::Empty => {}
            PatternContentView::Notes {
                steps,
                sub_notes,
                ghost_notes,
                ghosts_visible,
                compose_halo,
                tuplet_split_prompt,
                pitch_range,
                zone_labels,
            } => {
                draw_notes_roll(
                    dl,
                    content_area,
                    view,
                    &NotesRollData {
                        steps,
                        sub_notes,
                        ghost_notes,
                        ghosts_visible: *ghosts_visible,
                        compose_halo: compose_halo.as_ref(),
                        tuplet_split_prompt: *tuplet_split_prompt,
                        pitch_range: *pitch_range,
                        zone_labels,
                        v_zoom,
                        pitch_scroll,
                    },
                    accent,
                    theme,
                );
            }
            PatternContentView::Rhythm { steps } => {
                draw_rhythm_pads(dl, content_area, view, steps, accent, theme);
            }
            PatternContentView::Values {
                unit,
                mode,
                range,
                curve,
                points,
                cursor_value,
                cursor_authored,
            } => {
                draw_value_curve(
                    dl,
                    content_area,
                    view,
                    &ValueCurveData {
                        unit: *unit,
                        mode_label: mode.label(),
                        range: *range,
                        curve,
                        points,
                        cursor_value: *cursor_value,
                        cursor_authored: *cursor_authored,
                    },
                    accent,
                    theme,
                );
            }
        }

        if let (Some(ctrl_rect), Some(stage)) = (transform_controls_rect, &view.transform_stage) {
            draw_transform_controls_bar(dl, ctrl_rect, stage, accent, theme);
        }
    });
}

fn draw_collapsed_tree_bar(
    dl: &mut DisplayList,
    bar: Rect,
    tile_id: TileId,
    active_id: u64,
    view: &PatternDeckView,
    hide_main_source_chip: bool,
    theme: &Theme,
) {
    let font = theme.font.caption;
    let cw = theme.char_width(font).max(1.0);
    let pill_h = (bar.h - 4.0).max(14.0);
    let py = bar.y + 2.0;
    let mut x = bar.x;

    let tree_lbl = "▸ Tree";
    let tree_w = (tree_lbl.chars().count() as f32 * cw + 14.0).max(theme.scale_px(54.0));
    let tree_r = Rect::new(x, py, tree_w, pill_h);
    dl.panel(
        tree_r,
        theme.surface.recessed,
        theme.border.hairline,
        theme.radii.badge,
        1.0,
        0.0,
    );
    dl.text(
        tree_r,
        tree_lbl,
        font,
        true,
        theme.text.secondary,
        TextAlign::Center,
    );
    dl.push_hit_rect(tree_r, HitTarget::Pattern(PatternHit::TreeToggle(tile_id)));
    x += tree_w + 5.0;

    let new_lbl = "+ New";
    let new_w = (new_lbl.chars().count() as f32 * cw + 12.0).max(theme.scale_px(48.0));
    if x + new_w <= bar.right() {
        let nr = Rect::new(x, py, new_w, pill_h);
        dl.panel(
            nr,
            theme.surface.elevated,
            theme.border.hairline,
            theme.radii.badge,
            1.0,
            0.0,
        );
        dl.text(
            nr,
            new_lbl,
            font,
            true,
            theme.text.secondary,
            TextAlign::Center,
        );
        dl.push_hit_rect(
            nr,
            HitTarget::Pattern(PatternHit::NewMaterialButton { tile: tile_id }),
        );
        x += new_w + 5.0;
    }

    let branch_lbl = "+ Branch";
    let branch_w = (branch_lbl.chars().count() as f32 * cw + 14.0).max(theme.scale_px(64.0));
    if x + branch_w <= bar.right() {
        let br = Rect::new(x, py, branch_w, pill_h);
        let (bg, _, fg) = theme.pill_colors(theme.accent.focus, false);
        dl.panel(
            br,
            bg,
            theme.subtle_border(theme.accent.focus),
            theme.radii.badge,
            1.0,
            0.06,
        );
        dl.text(br, branch_lbl, font, true, fg, TextAlign::Center);
        dl.push_hit_rect(
            br,
            HitTarget::Pattern(PatternHit::BranchButton {
                tile: tile_id,
                node_id: active_id,
            }),
        );
        x += branch_w + 8.0;
    }

    let main_upstream_id = hide_main_source_chip
        .then(|| view.transform_stage.as_ref().map(|s| s.source_node_id))
        .flatten();
    for chip in &view.sources {
        if main_upstream_id == Some(chip.id) {
            continue;
        }
        let byp = if chip.bypassed { " · BYP" } else { "" };
        let lbl = format!("↪ {} ({}{byp})", chip.name, chip.kind_label);
        let w = (lbl.chars().count() as f32 * cw + 14.0).min(theme.scale_px(210.0));
        if x + w > bar.right() {
            break;
        }
        let r = Rect::new(x, py, w, pill_h);
        let ccol = if chip.bypassed {
            theme.badges.bypass
        } else {
            theme.track_color(chip.id as usize)
        };
        let (bg, bdr, fg) = theme.pill_colors(ccol, chip.selected && view.focused);
        dl.panel(r, bg, bdr, theme.radii.badge, 1.0, 0.0);
        let max_c = ((r.w - 10.0) / cw).max(4.0) as usize;
        dl.text(
            r.inset(5.0, 0.0),
            trim_label(&lbl, max_c),
            font,
            chip.selected,
            fg,
            TextAlign::Left,
        );
        dl.push_hit_rect(
            r,
            HitTarget::Pattern(PatternHit::SourceChip { node_id: chip.id }),
        );
        x += w + 5.0;
    }
}

fn draw_material_tree_rail(
    dl: &mut DisplayList,
    rail: Rect,
    tile_id: TileId,
    tree: &MaterialTreeView,
    focused: bool,
    accent: Color,
    theme: &Theme,
) {
    if rail.is_empty() {
        return;
    }
    dl.with_clip(rail, |dl| {
        dl.panel(
            rail,
            theme.surface.recessed,
            theme.border.hairline,
            theme.radii.badge,
            1.0,
            0.0,
        );
        let inner = rail.inset(6.0, 5.0);
        let font = theme.font.caption;
        let cw = theme.char_width(font).max(1.0);
        let hdr_h = theme.scale_px(18.0).clamp(16.0, 24.0);
        let btn_row_h = theme.scale_px(21.0).clamp(18.0, 28.0);
        let (hdr, after_hdr) = inner.split_top(hdr_h);
        let (btn_row, body) = after_hdr.split_top(btn_row_h + 4.0);

        // Header: collapse toggle `▾ MATERIAL`
        dl.text(
            hdr,
            trim_label("▾ MATERIAL", (hdr.w / cw).max(4.0) as usize),
            font,
            true,
            if focused {
                theme.accent.focus
            } else {
                theme.text.secondary
            },
            TextAlign::Left,
        );
        dl.push_hit_rect(hdr, HitTarget::Pattern(PatternHit::TreeToggle(tile_id)));

        // Action row: `[+ New]` (standalone root material) + `[+ Branch]` (derived child)
        let btn_y = btn_row.y + 2.0;
        let gap = 4.0;
        let half_w = ((btn_row.w - gap) * 0.5).max(28.0);
        let new_r = Rect::new(btn_row.x, btn_y, half_w, btn_row_h - 2.0);
        dl.panel(
            new_r,
            theme.surface.elevated,
            theme.border.hairline,
            theme.radii.badge,
            1.0,
            0.0,
        );
        dl.text(
            new_r,
            "+ New",
            font,
            true,
            theme.text.secondary,
            TextAlign::Center,
        );
        dl.push_hit_rect(
            new_r,
            HitTarget::Pattern(PatternHit::NewMaterialButton { tile: tile_id }),
        );

        let branch_r = Rect::new(new_r.right() + gap, btn_y, half_w, btn_row_h - 2.0);
        let (bbg, _, bfg) = theme.pill_colors(theme.accent.focus, false);
        dl.panel(
            branch_r,
            bbg,
            theme.subtle_border(theme.accent.focus),
            theme.radii.badge,
            1.0,
            0.06,
        );
        dl.text(branch_r, "+ Branch", font, true, bfg, TextAlign::Center);
        dl.push_hit_rect(
            branch_r,
            HitTarget::Pattern(PatternHit::BranchButton {
                tile: tile_id,
                node_id: tree.active.id,
            }),
        );

        dl.fill(
            Rect::new(inner.x, btn_row.bottom() + 1.0, inner.w, 1.0),
            theme.border.hairline,
        );

        // Pre-compute card Y positions so we can draw one clean continuous vertical connector spine.
        let mut y = body.y + 5.0;
        let max_y = body.bottom();
        let micro_font = theme.font.micro;
        let sec_hdr_h = theme.scale_px(13.0).clamp(11.0, 18.0);
        let card_h = theme.scale_px(28.0).clamp(24.0, 38.0);
        let card_gap = theme.scale_px(4.0).max(3.0);
        let active_h = if tree.lane_uses.is_empty() {
            theme.scale_px(32.0).clamp(28.0, 44.0)
        } else {
            theme.scale_px(44.0).clamp(38.0, 58.0)
        };

        let spine_x = body.x + 5.0;
        let card_x = body.x + 12.0;
        let card_w = (body.w - 12.0).max(40.0);

        let mut up_rects: Vec<(&MaterialTreeItem, Rect)> = Vec::new();
        let mut up_hdr_y: Option<f32> = None;
        if !tree.upstream.is_empty() && y + sec_hdr_h + card_h <= max_y {
            up_hdr_y = Some(y);
            y += sec_hdr_h + 2.0;
            for item in &tree.upstream {
                if y + card_h > max_y {
                    break;
                }
                up_rects.push((item, Rect::new(card_x, y, card_w, card_h)));
                y += card_h + card_gap;
            }
            y += 2.0;
        }

        let active_rect = if y + active_h <= max_y {
            let r = Rect::new(card_x, y, card_w, active_h);
            y += active_h + 6.0;
            Some(r)
        } else {
            None
        };

        let mut down_rects: Vec<(&MaterialTreeItem, Rect)> = Vec::new();
        let mut down_hdr_y: Option<f32> = None;
        if !tree.downstream.is_empty() && y + sec_hdr_h + card_h <= max_y {
            down_hdr_y = Some(y);
            y += sec_hdr_h + 2.0;
            for item in &tree.downstream {
                if y + card_h > max_y {
                    break;
                }
                down_rects.push((item, Rect::new(card_x, y, card_w, card_h)));
                y += card_h + card_gap;
            }
        }

        // Draw continuous vertical tree spine linking all visible nodes.
        let mut node_ys: Vec<f32> = Vec::new();
        for (_, r) in &up_rects {
            node_ys.push(r.y + r.h * 0.5);
        }
        if let Some(ar) = active_rect {
            node_ys.push(ar.y + ar.h * 0.5);
        }
        for (_, r) in &down_rects {
            node_ys.push(r.y + r.h * 0.5);
        }
        if let (Some(&first_y), Some(&last_y)) = (node_ys.first(), node_ys.last()) {
            let spine_col = theme.dimmed(accent, 0.42);
            if last_y > first_y + 1.0 {
                dl.fill(
                    Rect::new(spine_x, first_y, 1.5, last_y - first_y),
                    spine_col,
                );
            }
            for &ny in &node_ys {
                dl.fill(Rect::new(spine_x, ny - 0.5, 7.0, 1.0), spine_col);
                dl.rounded(Rect::new(spine_x - 1.5, ny - 2.0, 4.0, 4.0), spine_col, 2.0);
            }
        }

        if let Some(hy) = up_hdr_y {
            dl.text(
                Rect::new(card_x, hy, card_w, sec_hdr_h),
                "UPSTREAM",
                micro_font,
                true,
                theme.text.muted,
                TextAlign::Left,
            );
            for (item, card) in up_rects {
                draw_material_tree_card(dl, card, tile_id, item, None, focused, accent, theme);
            }
        }

        if let Some(card) = active_rect {
            let lane_summary = if tree.lane_uses.is_empty() {
                None
            } else {
                Some(format!("▶ {}", tree.lane_uses.join(" · ")))
            };
            draw_material_tree_card(
                dl,
                card,
                tile_id,
                &tree.active,
                lane_summary.as_deref(),
                focused,
                accent,
                theme,
            );
        }

        if let Some(hy) = down_hdr_y {
            dl.text(
                Rect::new(card_x, hy, card_w, sec_hdr_h),
                "BRANCHES",
                micro_font,
                true,
                theme.text.muted,
                TextAlign::Left,
            );
            for (item, card) in down_rects {
                draw_material_tree_card(dl, card, tile_id, item, None, focused, accent, theme);
            }
        } else if tree.upstream.is_empty() && y + 26.0 <= max_y {
            dl.text(
                Rect::new(body.x + 2.0, y + 4.0, body.w - 4.0, 14.0),
                "No branches yet",
                micro_font,
                false,
                theme.text.muted,
                TextAlign::Left,
            );
            dl.text(
                Rect::new(body.x + 2.0, y + 18.0, body.w - 4.0, 14.0),
                "+ Branch derives live",
                micro_font,
                false,
                theme.text.muted,
                TextAlign::Left,
            );
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn draw_material_tree_card(
    dl: &mut DisplayList,
    card: Rect,
    tile_id: TileId,
    item: &MaterialTreeItem,
    subtitle: Option<&str>,
    focused: bool,
    active_accent: Color,
    theme: &Theme,
) {
    let indent = match item.role {
        MaterialTreeRole::Active => 0.0,
        MaterialTreeRole::Upstream => ((item.depth.saturating_sub(1)) as f32 * 6.0).min(18.0),
        MaterialTreeRole::Downstream => (item.depth as f32 * 6.0).min(18.0),
    };
    let r = Rect::new(card.x + indent, card.y, (card.w - indent).max(40.0), card.h);
    let col = if item.bypassed {
        theme.badges.bypass
    } else if item.role == MaterialTreeRole::Active {
        active_accent
    } else {
        theme.track_color(item.id as usize)
    };
    let is_active = item.role == MaterialTreeRole::Active;
    let (bg, bdr, fg, glow) = if is_active {
        let (bg, bdr, fg) = theme.pill_colors(col, focused);
        (bg, bdr, fg, if focused { 0.14 } else { 0.04 })
    } else {
        (
            theme.surface.elevated,
            theme.border.hairline,
            if item.bypassed {
                theme.text.muted
            } else {
                theme.text.primary
            },
            0.0,
        )
    };

    if indent > 2.0 {
        // Subtle tree connector elbow on the left margin.
        let cx = card.x + indent - 4.0;
        dl.fill(
            Rect::new(cx, card.y + 4.0, 1.0, card.h * 0.5),
            theme.border.subtle,
        );
        dl.fill(
            Rect::new(cx, card.y + card.h * 0.5, 4.0, 1.0),
            theme.border.subtle,
        );
    }

    dl.panel(
        r,
        bg,
        bdr,
        theme.radii.badge,
        if is_active { 1.4 } else { 1.0 },
        glow,
    );
    // Left accent rail
    dl.fill(
        Rect::new(r.x + 1.0, r.y + 3.0, 2.5, (r.h - 6.0).max(2.0)),
        col,
    );

    let title_font = theme.font.caption;
    let meta_font = theme.font.micro;
    let cw = theme.char_width(title_font).max(1.0);
    let mcw = theme.char_width(meta_font).max(1.0);
    let line_h = if subtitle.is_some() {
        (r.h - 4.0) / 3.0
    } else {
        (r.h - 4.0) * 0.5
    }
    .max(10.0);

    // Optional `→N` fan-out badge on the right when shared (`>= 2` consumers).
    let fan_w = if item.pointer_count >= 2 {
        let badge = format!("→{}", item.pointer_count);
        let bw = (badge.chars().count() as f32 * mcw + 8.0).max(theme.scale_px(22.0));
        let bh = line_h.clamp(11.0, 17.0);
        let br = Rect::new(r.right() - bw - 4.0, r.y + 2.0, bw, bh);
        let fan_col = if is_active {
            theme.accent.warning_key
        } else {
            theme.accent.focus
        };
        let (fbg, fbdr, ffg) = theme.pill_colors(fan_col, false);
        dl.panel(br, fbg, fbdr, 3.0, 1.0, 0.0);
        dl.text(br, badge, meta_font, true, ffg, TextAlign::Center);
        bw + 8.0
    } else {
        4.0
    };

    let prefix = match item.role {
        MaterialTreeRole::Upstream => {
            if item.is_main_source {
                "↑ "
            } else {
                "· "
            }
        }
        MaterialTreeRole::Active => "",
        MaterialTreeRole::Downstream => "↘ ",
    };
    let name_w = (r.w - fan_w - 8.0).max(12.0);
    let name_lbl = format!("{prefix}{}", item.name);
    dl.text(
        Rect::new(r.x + 7.0, r.y + 2.0, name_w, line_h),
        trim_label(&name_lbl, (name_w / cw).max(3.0) as usize),
        title_font,
        is_active,
        fg,
        TextAlign::Left,
    );

    let kind_lbl = if item.bypassed {
        format!("{} · BYP", item.kind_badge)
    } else {
        item.kind_badge.clone()
    };
    let kind_w = (r.w - 10.0).max(12.0);
    dl.text(
        Rect::new(r.x + 7.0, r.y + 2.0 + line_h, kind_w, line_h),
        trim_label(&kind_lbl, (kind_w / mcw).max(4.0) as usize),
        meta_font,
        false,
        theme.text.muted,
        TextAlign::Left,
    );

    if let Some(sub) = subtitle {
        dl.text(
            Rect::new(r.x + 7.0, r.y + 2.0 + line_h * 2.0, kind_w, line_h),
            trim_label(sub, (kind_w / mcw).max(4.0) as usize),
            meta_font,
            false,
            col,
            TextAlign::Left,
        );
    }

    dl.push_hit_rect(
        r,
        HitTarget::Pattern(PatternHit::TreeNode {
            tile: tile_id,
            node_id: item.id,
        }),
    );
}

fn draw_transform_upstream_strip(
    dl: &mut DisplayList,
    area: Rect,
    stage: &TransformStageView,
    view: &PatternDeckView,
    theme: &Theme,
) {
    if area.is_empty() {
        return;
    }
    dl.with_clip(area, |dl| {
        let src_col = theme.track_color(stage.source_node_id as usize);
        dl.panel(
            area,
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.badge,
            1.0,
            0.0,
        );
        let inner = area.inset(6.0, 3.0);
        let (hdr, plot) = inner.split_top(16.0);
        let font = (theme.font.small - 1.0).max(8.5);
        let cw = theme.char_width(font).max(1.0);

        let jump_lbl = "↗ Open Source";
        let jump_w = (jump_lbl.chars().count() as f32 * cw + 12.0).min(hdr.w * 0.45);
        let lbl_w = (hdr.w - jump_w - 6.0).max(20.0);
        let hdr_text = format!(
            "UPSTREAM SOURCE · {} ({})",
            stage.source_name, stage.source_kind_label
        );
        dl.text(
            Rect::new(hdr.x, hdr.y, lbl_w, hdr.h),
            trim_label(&hdr_text, (lbl_w / cw).max(6.0) as usize),
            font,
            true,
            src_col,
            TextAlign::Left,
        );
        let jump_r = Rect::new(hdr.right() - jump_w, hdr.y, jump_w, hdr.h - 1.0);
        let (jbg, jbdr, jfg) = theme.pill_colors(src_col, false);
        dl.panel(jump_r, jbg, jbdr, theme.radii.badge, 1.0, 0.0);
        dl.text(jump_r, jump_lbl, font, true, jfg, TextAlign::Center);
        dl.push_hit_rect(
            jump_r,
            HitTarget::Pattern(PatternHit::SourceChip {
                node_id: stage.source_node_id,
            }),
        );

        let raw_plot = plot.inset(0.0, 2.0);
        if raw_plot.is_empty() {
            return;
        }
        // Align step grid horizontally with the Notes pitch gutter directly below.
        let align_gutter = match &view.content {
            PatternContentView::Notes { zone_labels, .. } => {
                notes_pitch_gutter_width(area.w, !zone_labels.is_empty(), theme)
            }
            _ => 0.0,
        };
        let gutter_inner = (align_gutter - 6.0).max(0.0);
        let plot = if gutter_inner > 0.0 && raw_plot.w > gutter_inner + 40.0 {
            let gutter_r = Rect::new(raw_plot.x, raw_plot.y, gutter_inner - 4.0, raw_plot.h);
            dl.text(
                gutter_r,
                "IN",
                font,
                true,
                theme.text.muted,
                TextAlign::Center,
            );
            dl.fill(
                Rect::new(raw_plot.x + gutter_inner - 1.0, raw_plot.y, 1.0, raw_plot.h),
                theme.border.hairline,
            );
            Rect::new(
                raw_plot.x + gutter_inner,
                raw_plot.y,
                raw_plot.w - gutter_inner,
                raw_plot.h,
            )
        } else {
            raw_plot
        };
        // Subtle beat grid lines aligned with the main roll below.
        let steps = view.page_steps.max(1);
        let step_w = plot.w / steps as f32;
        for s in 0..steps {
            let abs_s = view.page_start + s;
            if view.steps_per_beat > 0 && abs_s.is_multiple_of(view.steps_per_beat) {
                let gx = plot.x + s as f32 * step_w;
                let is_bar = view.steps_per_bar > 0 && abs_s.is_multiple_of(view.steps_per_bar);
                dl.fill(Rect::new(gx, plot.y, 1.0, plot.h), theme.grid_line(is_bar));
            }
        }

        match &stage.upstream_preview {
            TransformUpstreamPreview::Notes { notes, pitch_range } => {
                let (lo, hi) = *pitch_range;
                let span = f32::from(hi.saturating_sub(lo).max(1));
                let note_h = (plot.h / (span + 1.0)).clamp(3.0, 8.0);
                for &(step_rel, midi, gate) in notes {
                    if step_rel >= steps {
                        continue;
                    }
                    let nx = plot.x + step_rel as f32 * step_w + 1.0;
                    let nw = (gate.clamp(0.25, steps as f32) * step_w - 2.0)
                        .clamp(3.0, (plot.right() - nx).max(3.0));
                    let t = (f32::from(midi.saturating_sub(lo)) / span).clamp(0.0, 1.0);
                    let ny = plot.bottom() - note_h - t * (plot.h - note_h).max(0.0);
                    dl.rounded_glow(
                        Rect::new(nx, ny, nw, note_h),
                        theme.glow_tint(src_col, 0.85),
                        2.0,
                        0.12,
                    );
                }
            }
            TransformUpstreamPreview::Rhythm { hits } if !hits.is_empty() => {
                let sw = plot.w / hits.len() as f32;
                for (i, &on) in hits.iter().enumerate() {
                    let cell = Rect::new(
                        plot.x + i as f32 * sw + 1.0,
                        plot.y + 4.0,
                        (sw - 2.0).max(2.0),
                        (plot.h - 8.0).max(4.0),
                    );
                    if on {
                        dl.rounded_glow(cell, src_col, 2.0, 0.18);
                    } else {
                        dl.rounded(cell, theme.dimmed(theme.border.hairline, 0.5), 2.0);
                    }
                }
            }
            TransformUpstreamPreview::Values { points } if points.len() >= 2 => {
                let n = points.len();
                let pts: Vec<(f32, f32)> = points
                    .iter()
                    .enumerate()
                    .map(|(i, &v)| {
                        (
                            plot.x + plot.w * (i as f32 / (n - 1) as f32),
                            plot.bottom() - 2.0 - v * (plot.h - 4.0).max(1.0),
                        )
                    })
                    .collect();
                dl.polyline(&pts, 1.6, src_col, 0.18, Some((plot.bottom(), 0.14)));
            }
            _ => {}
        }

        draw_playheads(dl, plot, view, theme);
    });
}

fn draw_transform_controls_bar(
    dl: &mut DisplayList,
    area: Rect,
    stage: &TransformStageView,
    accent: Color,
    theme: &Theme,
) {
    if area.is_empty() {
        return;
    }
    dl.with_clip(area, |dl| {
        dl.panel(
            area,
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.badge,
            1.0,
            0.0,
        );
        let inner = area.inset(8.0, 5.0);
        let font = (theme.font.small - 0.5).max(9.0);
        let micro_font = (theme.font.small - 1.5).max(8.5);
        let cw = theme.char_width(font).max(1.0);

        let left_w = 122.0_f32.min((inner.w * 0.32).max(84.0));
        let left_r = Rect::new(inner.x, inner.y, left_w, inner.h);
        dl.text(
            Rect::new(left_r.x, left_r.y, left_r.w, 15.0),
            trim_label(&stage.op_label, (left_r.w / cw).max(5.0) as usize),
            font,
            true,
            if stage.bypassed {
                theme.badges.bypass
            } else {
                accent
            },
            TextAlign::Left,
        );

        let mut btn_y = left_r.y + 18.0;
        if stage.is_apply {
            let byp_r = Rect::new(left_r.x, btn_y, left_r.w.min(92.0), 17.0);
            let byp_col = if stage.bypassed {
                theme.badges.bypass
            } else {
                theme.accent.playhead
            };
            let (bg, bdr, fg) = theme.pill_colors(byp_col, !stage.bypassed);
            dl.panel(byp_r, bg, bdr, theme.radii.badge, 1.0, 0.0);
            dl.text(
                byp_r,
                if stage.bypassed { "BYPASSED" } else { "ACTIVE" },
                micro_font,
                true,
                fg,
                TextAlign::Center,
            );
            dl.push_hit_rect(
                byp_r,
                HitTarget::Pattern(PatternHit::TransformBypass {
                    node_id: stage.node_id,
                }),
            );
            btn_y += 20.0;
        }

        if let Some(mode_lbl) = &stage.mode_label {
            if btn_y + 16.0 <= left_r.bottom() + 1.0 {
                let mode_r = Rect::new(left_r.x, btn_y, left_r.w.min(104.0), 17.0);
                let (bg, bdr, fg) = theme.pill_colors(theme.accent.focus, false);
                dl.panel(mode_r, bg, bdr, theme.radii.badge, 1.0, 0.0);
                dl.text(
                    mode_r,
                    trim_label(
                        &format!("Mode: {mode_lbl} ▸"),
                        (mode_r.w / theme.char_width(micro_font).max(1.0)) as usize,
                    ),
                    micro_font,
                    true,
                    fg,
                    TextAlign::Center,
                );
                dl.push_hit_rect(
                    mode_r,
                    HitTarget::Pattern(PatternHit::TransformModeCycle {
                        node_id: stage.node_id,
                    }),
                );
            }
        }

        // Right cluster: 270° RotaryDials for every NodeParam on this transform.
        let dials_x = left_r.right() + 8.0;
        let dials_w = (inner.right() - dials_x).max(0.0);
        if stage.controls.is_empty() || dials_w < 64.0 {
            if dials_w >= 80.0 {
                dl.text(
                    Rect::new(dials_x, inner.y, dials_w, inner.h),
                    if stage.is_apply {
                        "Pure structural transform · click Active to A/B bypass"
                    } else {
                        "Edit notes on roll above to author sparse Δ overrides"
                    },
                    micro_font,
                    false,
                    theme.text.muted,
                    TextAlign::Left,
                );
            }
            return;
        }

        dl.fill(
            Rect::new(dials_x - 4.0, inner.y + 2.0, 1.0, inner.h - 4.0),
            theme.border.hairline,
        );

        let card_gap = 6.0;
        let count = stage.controls.len();
        let card_w = ((dials_w - card_gap * (count.saturating_sub(1)) as f32) / count as f32)
            .clamp(70.0, 108.0);
        let mut dx = dials_x;
        for ctrl in &stage.controls {
            if dx + 60.0 > inner.right() {
                break;
            }
            let w = card_w.min(inner.right() - dx);
            let card = Rect::new(dx, inner.y, w, inner.h);
            let dial_col = if ctrl.controlled {
                theme.accent.modulation
            } else {
                accent
            };
            dl.panel(
                card,
                theme.surface.elevated,
                if ctrl.controlled {
                    theme.subtle_border(dial_col)
                } else {
                    theme.border.hairline
                },
                theme.radii.badge,
                1.0,
                0.0,
            );
            dl.text(
                Rect::new(card.x + 3.0, card.y + 2.0, card.w - 6.0, 12.0),
                trim_label(
                    ctrl.label,
                    ((card.w - 6.0) / theme.char_width(micro_font).max(1.0)) as usize,
                ),
                micro_font,
                true,
                theme.text.secondary,
                TextAlign::Center,
            );
            let radius = ((card.h - 28.0) * 0.44).clamp(9.0, 14.0);
            let cx = card.x + card.w * 0.5;
            let cy = card.y + 14.0 + radius + 1.0;
            draw_rotary_dial(
                dl,
                &RotaryDialSpec {
                    cx,
                    cy,
                    radius,
                    stroke: 2.2,
                    base_norm: ctrl.base_norm,
                    effective_norm: ctrl.effective_norm,
                    bipolar: ctrl.bipolar,
                    show_inner_cap: true,
                    mod_from_origin: false,
                    rim_dot_only: false,
                    disabled: stage.bypassed,
                    active: true,
                    accent: dial_col,
                },
                theme,
            );
            dl.text(
                Rect::new(card.x + 3.0, card.bottom() - 13.0, card.w - 6.0, 12.0),
                trim_label(
                    &ctrl.value_label,
                    ((card.w - 6.0) / theme.char_width(micro_font).max(1.0)) as usize,
                ),
                micro_font,
                true,
                if stage.bypassed {
                    theme.text.muted
                } else {
                    theme.text.primary
                },
                TextAlign::Center,
            );
            dl.push_hit_rect(
                card,
                HitTarget::Pattern(PatternHit::TransformDial {
                    node_id: stage.node_id,
                    param: ctrl.param,
                }),
            );
            dx += w + card_gap;
        }
    });
}

fn draw_compact_source_previews(
    dl: &mut DisplayList,
    preview_area: Rect,
    previews: &[cadence_app::view::SourcePreviewStrip],
    strip_h: f32,
    theme: &Theme,
) {
    let label_w = 104.0;
    for (idx, sp) in previews.iter().enumerate() {
        let sy = preview_area.y + idx as f32 * strip_h;
        if sy + strip_h > preview_area.bottom() {
            break;
        }
        let row = Rect::new(preview_area.x, sy, preview_area.w, strip_h - 3.0);
        let scol = theme.track_color(sp.id as usize);
        dl.rounded(row, theme.dimmed(theme.surface.recessed, 0.75), 3.0);
        let max_c = ((label_w - 8.0) / theme.char_width(theme.font.small - 1.0)) as usize;
        dl.text(
            Rect::new(row.x + 6.0, row.y, label_w - 8.0, row.h),
            trim_label(&format!("↪ {}", sp.name), max_c),
            theme.font.small - 1.0,
            false,
            scol,
            TextAlign::Left,
        );
        let plot = Rect::new(
            row.x + label_w,
            row.y + 2.0,
            (row.w - label_w - 6.0).max(1.0),
            (row.h - 4.0).max(1.0),
        );
        match &sp.kind {
            SourcePreviewKind::Rhythm(hits) if !hits.is_empty() => {
                let sw = plot.w / hits.len() as f32;
                for (i, &on) in hits.iter().enumerate() {
                    if on {
                        dl.rounded_glow(
                            Rect::new(
                                plot.x + i as f32 * sw + 1.0,
                                plot.y + 1.0,
                                (sw - 2.0).max(2.0),
                                plot.h - 2.0,
                            ),
                            scol,
                            2.0,
                            0.18,
                        );
                    }
                }
            }
            SourcePreviewKind::Notes(notes) if !notes.is_empty() => {
                let sw = plot.w / notes.len() as f32;
                for (i, opt) in notes.iter().enumerate() {
                    if let Some(norm) = opt {
                        let ny = plot.bottom() - 3.0 - norm * (plot.h - 5.0).max(1.0);
                        dl.rounded_glow(
                            Rect::new(plot.x + i as f32 * sw + 1.0, ny, (sw - 2.0).max(3.0), 3.5),
                            scol,
                            1.5,
                            0.22,
                        );
                    }
                }
            }
            SourcePreviewKind::Values(vals) if vals.len() >= 2 => {
                let n = vals.len();
                let pts: Vec<(f32, f32)> = vals
                    .iter()
                    .enumerate()
                    .map(|(i, &v)| {
                        (
                            plot.x + plot.w * (i as f32 / (n - 1) as f32),
                            plot.bottom() - 1.0 - v * (plot.h - 2.0).max(1.0),
                        )
                    })
                    .collect();
                dl.polyline(&pts, 1.6, scol, 0.20, Some((plot.bottom(), 0.16)));
            }
            _ => {}
        }
    }
}

fn playhead_color(kind: PlaybackUse, theme: &Theme) -> Color {
    match kind {
        PlaybackUse::Placement => theme.accent.playhead,
        PlaybackUse::Override => theme.accent.override_bar,
        PlaybackUse::Audition => theme.accent.audition,
        PlaybackUse::Modulation => theme.accent.modulation,
    }
}

fn draw_playheads(dl: &mut DisplayList, grid: Rect, view: &PatternDeckView, theme: &Theme) {
    let start = view.page_start as f64;
    let count = view.page_steps.max(1) as f64;
    for ph in &view.playheads {
        if ph.position >= start && ph.position <= start + count {
            let x = grid.x + ((ph.position - start) / count) as f32 * grid.w;
            let col = playhead_color(ph.kind, theme);
            dl.rounded_glow(
                Rect::new(x - 1.0, grid.y, 2.0, grid.h),
                col,
                0.0,
                theme.glow.playhead,
            );
        }
    }
}

struct NotesRollData<'a> {
    steps: &'a [cadence_app::view::PatternNoteStep],
    sub_notes: &'a [cadence_app::view::SubStepNoteView],
    ghost_notes: &'a [GhostNoteView],
    ghosts_visible: bool,
    compose_halo: Option<&'a ComposeContinuationView>,
    tuplet_split_prompt: bool,
    pitch_range: (u8, u8),
    zone_labels: &'a [(u8, String)],
    v_zoom: f32,
    pitch_scroll: isize,
}

struct PatternSubHeader<'a> {
    readout: &'a str,
    emphasized: bool,
    pill_label: &'a str,
    pill_w: f32,
    pill_color: Color,
}

fn draw_pattern_sub_header(
    dl: &mut DisplayList,
    bar_rect: Rect,
    spec: &PatternSubHeader<'_>,
    theme: &Theme,
) {
    dl.panel(
        bar_rect,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.badge,
        1.0,
        0.0,
    );
    let text_w = (bar_rect.w - spec.pill_w - 18.0).max(20.0);
    let max_c = (text_w / theme.char_width(theme.font.small)).max(8.0) as usize;
    dl.text(
        Rect::new(bar_rect.x + 8.0, bar_rect.y, text_w, bar_rect.h),
        trim_label(spec.readout, max_c),
        theme.font.small,
        spec.emphasized,
        if spec.emphasized {
            theme.text.primary
        } else {
            theme.text.muted
        },
        TextAlign::Left,
    );
    let pill_r = Rect::new(
        bar_rect.right() - spec.pill_w - 4.0,
        bar_rect.y + 2.0,
        spec.pill_w,
        bar_rect.h - 4.0,
    );
    let (pbg, pborder, pfg) = theme.pill_colors(spec.pill_color, false);
    dl.panel(pill_r, pbg, pborder, theme.radii.badge, 1.0, 0.0);
    dl.text(
        pill_r,
        spec.pill_label,
        theme.font.small - 1.5,
        true,
        pfg,
        TextAlign::Center,
    );
}

fn compact_scale_header(
    root_note: &str,
    scale_name: &str,
    scale_short_name: &str,
    max_chars: usize,
) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let full = format!("{root_note} {scale_name}");
    if full.chars().count() <= max_chars {
        return full;
    }
    trim_label(&format!("{root_note} {scale_short_name}"), max_chars)
}

/// Shared horizontal pitch-gutter width for `Notes` piano rolls and aligned upstream strips.
fn notes_pitch_gutter_width(area_w: f32, has_zones: bool, theme: &Theme) -> f32 {
    if has_zones {
        theme.scale_px(82.0).min((area_w * 0.28).max(48.0))
    } else {
        theme.scale_px(48.0).clamp(40.0, 72.0)
    }
}

fn draw_notes_roll(
    dl: &mut DisplayList,
    area: Rect,
    view: &PatternDeckView,
    data: &NotesRollData<'_>,
    accent: Color,
    theme: &Theme,
) {
    let NotesRollData {
        steps,
        sub_notes,
        ghost_notes,
        ghosts_visible,
        compose_halo,
        tuplet_split_prompt,
        pitch_range,
        zone_labels,
        v_zoom,
        pitch_scroll,
    } = *data;
    let has_zones = !zone_labels.is_empty();
    let gutter_w = notes_pitch_gutter_width(area.w, has_zones, theme);
    let voice_bar_h = if area.h >= 120.0 {
        theme.scale_px(22.0).clamp(18.0, 30.0)
    } else {
        0.0
    };
    let (voice_bar, rest_area) = area.split_top(voice_bar_h);
    let vel_h = if rest_area.h >= 145.0 {
        theme.scale_px(42.0).clamp(34.0, 62.0)
    } else {
        0.0
    };
    let (top, vel_area) = rest_area.split_bottom(vel_h);
    let (step_hdr, after_hdr) = top.split_top(theme.scale_px(20.0).clamp(17.0, 28.0));
    let has_step_badges = steps
        .iter()
        .any(|s| s.event_badge.is_some() || s.overridden || s.chord_symbol.is_some());
    let badge_strip_h = if has_step_badges && after_hdr.h >= 84.0 {
        theme.scale_px(16.0).clamp(14.0, 22.0)
    } else {
        0.0
    };
    let (badge_strip, roll_body) = after_hdr.split_top(badge_strip_h);

    // Focused step readout bar + self-explanatory `[Ghosts]` & `[Bloom]` toggles (no cryptic bare letters).
    if voice_bar_h >= 18.0 {
        let step_editable = view.editable_literal || view.is_placement_scope || view.is_variation;
        let bar_rect = Rect::new(voice_bar.x, voice_bar.y, voice_bar.w, voice_bar.h - 2.0);
        let focused_chord = steps
            .iter()
            .find(|s| s.selected)
            .and_then(|s| s.chord_symbol.as_deref());
        let readout = match (&view.voice_readout, focused_chord) {
            (Some(r), Some(ch)) => {
                format!(
                    "STEP {:02}/{:02}  ·  {ch}  ·  {r}",
                    view.cursor + 1,
                    view.period
                )
            }
            (Some(r), None) => format!("STEP {:02}/{:02}  ·  {r}", view.cursor + 1, view.period),
            (None, _) => format!("STEP {:02}/{:02}  ·  Rest", view.cursor + 1, view.period),
        };

        dl.panel(
            bar_rect,
            theme.surface.recessed,
            theme.border.hairline,
            theme.radii.badge,
            1.0,
            0.0,
        );

        let py = bar_rect.y + 2.0;
        let ph = (bar_rect.h - 4.0).max(12.0);
        let pfont = theme.font.micro;
        let pcw = theme.char_width(pfont).max(1.0);
        let mut rx = bar_rect.right() - 4.0;

        // Rightmost pill: `[Bloom]` toggle (when editable) or semantic state badge (`BYPASSED`/`DERIVED`).
        if step_editable && !has_zones {
            let bloom_lbl = if view.edit_mode { "● Bloom" } else { "Bloom" };
            let bw = (bloom_lbl.chars().count() as f32 * pcw + theme.scale_px(14.0))
                .max(theme.scale_px(54.0));
            rx -= bw;
            let br = Rect::new(rx, py, bw, ph);
            let (bg, bdr, fg) = if view.edit_mode {
                let (pbg, _, pfg) = theme.pill_colors(theme.accent.edit, true);
                (pbg, theme.focus_ring(theme.accent.edit), pfg)
            } else {
                (
                    theme.surface.elevated,
                    theme.border.hairline,
                    theme.text.secondary,
                )
            };
            dl.panel(
                br,
                bg,
                bdr,
                theme.radii.badge,
                1.0,
                if view.edit_mode { 0.14 } else { 0.0 },
            );
            dl.text(br, bloom_lbl, pfont, view.edit_mode, fg, TextAlign::Center);
            dl.push_hit_rect(br, HitTarget::Pattern(PatternHit::ComposeToggle));
            rx -= 5.0;
        } else if view.bypassed || !step_editable {
            let (tag_lbl, tag_col) = if view.bypassed {
                ("BYPASSED", theme.badges.bypass)
            } else {
                ("DERIVED", theme.accent.focus)
            };
            let tw = (tag_lbl.chars().count() as f32 * pcw + theme.scale_px(12.0))
                .max(theme.scale_px(52.0));
            rx -= tw;
            let tr = Rect::new(rx, py, tw, ph);
            let (bg, bdr, fg) = theme.pill_colors(tag_col, false);
            dl.panel(tr, bg, bdr, theme.radii.badge, 1.0, 0.0);
            dl.text(tr, tag_lbl, pfont, true, fg, TextAlign::Center);
            rx -= 5.0;
        }

        // `[Ghosts]` toggle pill when horizontal room allows.
        if !has_zones && bar_rect.w >= theme.scale_px(320.0) {
            let g_lbl = if ghosts_visible {
                "● Ghosts"
            } else {
                "Ghosts"
            };
            let gw = (g_lbl.chars().count() as f32 * pcw + theme.scale_px(14.0))
                .max(theme.scale_px(56.0));
            rx -= gw;
            let gr = Rect::new(rx, py, gw, ph);
            let (gbg, gborder, gfg) = if ghosts_visible {
                let (pbg, _, pfg) = theme.pill_colors(theme.badges.pointer, false);
                (pbg, theme.subtle_border(theme.badges.pointer), pfg)
            } else {
                (
                    theme.surface.elevated,
                    theme.border.hairline,
                    theme.text.muted,
                )
            };
            dl.panel(gr, gbg, gborder, theme.radii.badge, 1.0, 0.0);
            dl.text(gr, g_lbl, pfont, ghosts_visible, gfg, TextAlign::Center);
            dl.push_hit_rect(gr, HitTarget::Pattern(PatternHit::GhostsToggle));
            rx -= 6.0;
        }

        let text_w = (rx - bar_rect.x - 10.0).max(20.0);
        let max_c = (text_w / theme.char_width(theme.font.small)).max(6.0) as usize;
        dl.text(
            Rect::new(bar_rect.x + 8.0, bar_rect.y, text_w, bar_rect.h),
            trim_label(&readout, max_c),
            theme.font.small,
            view.voice_readout.is_some(),
            if view.voice_readout.is_some() {
                theme.text.primary
            } else {
                theme.text.muted
            },
            TextAlign::Left,
        );
    }

    let grid = Rect::new(
        roll_body.x + gutter_w,
        roll_body.y,
        (roll_body.w - gutter_w).max(1.0),
        roll_body.h,
    );
    let n_steps = steps.len().max(1);
    let step_w = grid.w / n_steps as f32;

    // Step numbers header.
    dl.fill(step_hdr, theme.surface.recessed);
    dl.push_hit_rect(
        Rect::new(grid.x, step_hdr.y, grid.w, step_hdr.h),
        HitTarget::Pattern(PatternHit::StepRuler),
    );
    let hdr_clip = Rect::new(
        step_hdr.x,
        step_hdr.y,
        (gutter_w - 2.0).max(1.0),
        step_hdr.h,
    );
    dl.with_clip(hdr_clip, |dl| {
        if has_zones {
            let hdr_font = theme.font.small - 1.0;
            let hdr_rect = Rect::new(
                step_hdr.x + 4.0,
                step_hdr.y,
                (gutter_w - 8.0).max(8.0),
                step_hdr.h,
            );
            let max_c = (hdr_rect.w / theme.char_width(hdr_font)).floor().max(3.0) as usize;
            dl.text(
                hdr_rect,
                trim_label("KIT PADS", max_c),
                hdr_font,
                true,
                theme.text.secondary,
                TextAlign::Left,
            );
        } else {
            let hdr_font = theme.font.small - 1.5;
            let hdr_rect = Rect::new(
                step_hdr.x + 2.0,
                step_hdr.y,
                (gutter_w - 4.0).max(8.0),
                step_hdr.h,
            );
            let max_c = (hdr_rect.w / theme.char_width(hdr_font)).floor().max(2.0) as usize;
            dl.text(
                hdr_rect,
                compact_scale_header(
                    &view.root_note,
                    view.scale_name,
                    view.scale_short_name,
                    max_c,
                ),
                hdr_font,
                true,
                theme.text.muted,
                TextAlign::Left,
            );
        }
    });
    let active_cur_col = if view.edit_mode {
        theme.accent.edit
    } else {
        theme.accent.focus
    };
    let bar_steps = view.steps_per_bar.max(1);
    let beat_steps = view.steps_per_beat.max(1);
    for (i, st) in steps.iter().enumerate() {
        let sx = grid.x + i as f32 * step_w;
        if st.selected {
            dl.fill(
                Rect::new(sx, step_hdr.y, step_w, step_hdr.h),
                theme.translucent_tint(active_cur_col, 0.85),
            );
        }
        let is_bar = st.step_index % bar_steps == 0;
        let is_beat = st.step_index % beat_steps == 0;
        if is_beat || step_w >= 26.0 || st.selected {
            dl.text(
                Rect::new(sx, step_hdr.y, step_w.max(22.0), step_hdr.h),
                format!("{:02}", st.step_index + 1),
                theme.font.small - 1.0,
                st.selected || is_bar || is_beat,
                if st.selected {
                    active_cur_col
                } else if st.overridden {
                    override_accent(view, theme)
                } else if is_bar {
                    theme.text.primary
                } else if is_beat {
                    theme.text.secondary
                } else {
                    theme.text.muted
                },
                TextAlign::Center,
            );
        }
    }

    // Optional compact sparse event / Variation delta badge strip (`×N`, `?P%`, `rK`, `Δ`).
    if badge_strip_h >= 12.0 {
        dl.fill(badge_strip, theme.dimmed(theme.surface.recessed, 0.82));
        dl.fill(
            Rect::new(
                badge_strip.x,
                badge_strip.bottom() - 1.0,
                badge_strip.w,
                1.0,
            ),
            theme.dimmed(theme.border.subtle, 0.75),
        );
        let badge_gutter = Rect::new(
            badge_strip.x + 2.0,
            badge_strip.y,
            (gutter_w - 6.0).max(8.0),
            badge_strip.h,
        );
        let strip_label = if view.is_variation {
            "Δ / EV"
        } else if view.is_placement_scope {
            "EXC"
        } else if steps.iter().any(|s| s.chord_symbol.is_some()) {
            "CHORD"
        } else {
            "EVENTS"
        };
        let bfont = (theme.font.small - 2.0).max(8.5);
        let max_g = (badge_gutter.w / theme.char_width(bfont)).floor().max(2.0) as usize;
        dl.text(
            badge_gutter,
            trim_label(strip_label, max_g),
            bfont,
            true,
            theme.text.muted,
            TextAlign::Right,
        );

        let strip_clip = Rect::new(grid.x, badge_strip.y, grid.w, badge_strip.h);
        dl.with_clip(strip_clip, |dl| {
            let bcw = theme.char_width(bfont);
            for (i, st) in steps.iter().enumerate() {
                let sx = grid.x + i as f32 * step_w;
                if st.selected {
                    dl.fill(
                        Rect::new(sx, badge_strip.y, step_w, badge_strip.h),
                        theme.translucent_tint(active_cur_col, 0.55),
                    );
                }
                let badge_spec: Option<(String, Color)> =
                    match (&st.event_badge, st.overridden, &st.chord_symbol) {
                        (Some(eb), true, _) => {
                            let col = step_event_badge_color(st, theme);
                            Some((format!("Δ {eb}"), col))
                        }
                        (Some(eb), false, _) => {
                            Some((eb.clone(), step_event_badge_color(st, theme)))
                        }
                        (None, true, Some(ch)) => {
                            Some((format!("Δ {ch}"), override_accent(view, theme)))
                        }
                        (None, true, None) => Some((
                            if st.active {
                                "Δ".into()
                            } else {
                                "Δ⊘".into()
                            },
                            override_accent(view, theme),
                        )),
                        (None, false, Some(ch)) => Some((
                            ch.clone(),
                            if st.selected {
                                theme.accent.warning_key
                            } else {
                                theme.accent.modulation
                            },
                        )),
                        (None, false, None) => None,
                    };
                if let Some((lbl, col)) = badge_spec {
                    let pr = Rect::new(
                        sx + 1.0,
                        badge_strip.y + 1.5,
                        (step_w - 2.0).max(10.0),
                        (badge_strip.h - 3.5).max(10.0),
                    );
                    let (pbg, pborder, pfg) = theme.pill_colors(col, false);
                    dl.panel(
                        pr,
                        pbg,
                        pborder,
                        theme.radii.badge,
                        0.8,
                        if st.selected { 0.16 } else { 0.0 },
                    );
                    let max_c = ((pr.w - 4.0) / bcw).floor().max(1.0) as usize;
                    dl.text(
                        pr.inset(2.0, 0.0),
                        trim_label(&lbl, max_c),
                        bfont,
                        true,
                        pfg,
                        TextAlign::Center,
                    );
                }
            }
        });
    }

    // Pitch rows with scale-degree highlighting (or Kit pad-zone highlighting).
    let focused_midi = steps.iter().find(|s| s.selected && s.active).map(|s| {
        s.voices
            .iter()
            .find(|v| v.selected)
            .map_or(s.midi, |v| v.midi)
    });
    let layout_focus_midi = if view.pitch_viewport_locked {
        None
    } else {
        focused_midi
    };
    let pitch_layout =
        PianoRollPitchLayout::new(pitch_range, grid, v_zoom, layout_focus_midi, pitch_scroll);
    let (lo, hi) = (pitch_layout.lo, pitch_layout.hi);
    let rows = pitch_layout.rows;
    let row_h = pitch_layout.row_h;
    let active_zone_midi = if has_zones { focused_midi } else { None };
    let root_zone_midi = zone_labels.first().map(|(m, _)| *m);

    dl.with_clip(grid, |dl| {
        for r_idx in pitch_layout.top_row..rows {
            let midi = hi.saturating_sub(r_idx as u8);
            let y = pitch_layout.y_for_row(r_idx);
            if y >= grid.bottom() {
                break;
            }
            let pc = midi % 12;
            let bg = if has_zones {
                let has_zone = PatternContentView::zone_label_for(zone_labels, midi).is_some();
                if active_zone_midi == Some(midi) {
                    theme.surface.key_root
                } else if has_zone {
                    if r_idx.is_multiple_of(2) {
                        theme.surface.key_scale
                    } else {
                        theme.surface.key_white
                    }
                } else {
                    theme.surface.key_black
                }
            } else if pc == view.root_pc {
                theme.surface.key_root
            } else if view.scale_pcs[pc as usize] {
                theme.surface.key_scale
            } else if matches!(pc, 1 | 3 | 6 | 8 | 10) {
                theme.surface.key_black
            } else {
                theme.surface.key_white
            };
            dl.fill(Rect::new(grid.x, y, grid.w, row_h), bg);
            dl.fill(
                Rect::new(grid.x, y + row_h - 1.0, grid.w, 1.0),
                theme.dimmed(theme.grid_line(false), 0.60),
            );
        }
    });

    // Y-axis gutter labels, clipped strictly to the left of step 01.
    let gutter_clip = Rect::new(
        roll_body.x,
        roll_body.y,
        (gutter_w - 2.0).max(1.0),
        roll_body.h,
    );
    dl.with_clip(gutter_clip, |dl| {
        for r_idx in pitch_layout.top_row..rows {
            let midi = hi.saturating_sub(r_idx as u8);
            let y = pitch_layout.y_for_row(r_idx);
            if y >= grid.bottom() {
                break;
            }
            let pc = midi % 12;
            if has_zones {
                if let Some(zone_name) = PatternContentView::zone_label_for(zone_labels, midi) {
                    if row_h >= 8.0 {
                        let font_sz = (theme.font.small - 1.0).min(row_h * 0.85).max(8.5);
                        let lbl_rect = Rect::new(
                            roll_body.x + 2.0,
                            y,
                            (gutter_w - 6.0).max(8.0),
                            row_h.max(12.0),
                        );
                        let max_c = ((lbl_rect.w - 4.0) / theme.char_width(font_sz))
                            .floor()
                            .max(3.0) as usize;
                        let raw = format!(
                            "{} {zone_name}",
                            midi_note_str_in_key(midi, view.prefers_flats)
                        );
                        let highlighted =
                            active_zone_midi == Some(midi) || root_zone_midi == Some(midi);
                        dl.text(
                            lbl_rect,
                            trim_label(&raw, max_c),
                            font_sz,
                            highlighted,
                            if highlighted {
                                theme.accent.focus
                            } else {
                                theme.text.secondary
                            },
                            TextAlign::Right,
                        );
                    }
                } else if row_h >= 12.0 || pc == 0 {
                    dl.text(
                        Rect::new(
                            roll_body.x + 2.0,
                            y,
                            (gutter_w - 6.0).max(8.0),
                            row_h.max(13.0),
                        ),
                        midi_note_str_in_key(midi, view.prefers_flats),
                        (theme.font.small - 1.0).min(row_h * 0.85).max(8.5),
                        false,
                        theme.text.muted,
                        TextAlign::Right,
                    );
                }
            } else if row_h >= 12.0 || pc == view.root_pc || pc == 0 {
                dl.text(
                    Rect::new(roll_body.x + 2.0, y, gutter_w - 6.0, row_h.max(13.0)),
                    midi_note_str_in_key(midi, view.prefers_flats),
                    (theme.font.small - 1.0).min(row_h * 0.85).max(8.5),
                    pc == view.root_pc,
                    if pc == view.root_pc {
                        theme.accent.focus
                    } else {
                        theme.text.muted
                    },
                    TextAlign::Right,
                );
            }
        }
    });

    // Vertical step/beat grid lines + active cursor / Variation override column wash.
    for (i, st) in steps.iter().enumerate() {
        let sx = grid.x + i as f32 * step_w;
        if st.overridden {
            dl.fill(
                Rect::new(sx, grid.y, step_w, grid.h),
                theme.translucent_tint(override_accent(view, theme), 0.25),
            );
        }
        if st.selected {
            dl.fill(
                Rect::new(sx, grid.y, step_w, grid.h),
                theme.translucent_tint(active_cur_col, 0.28),
            );
        }
        let line_col = if st.step_index % bar_steps == 0 {
            theme.grid_line(true)
        } else if st.step_index % beat_steps == 0 {
            theme.border.grid_beat
        } else {
            theme.grid_line(false)
        };
        dl.fill(Rect::new(sx, grid.y, 1.0, grid.h), line_col);
    }

    // Sibling-lane ghost notes, voice-leading splines, chord pillars, note pills, and Phrase Bloom Compose Halo.
    let mut compose_anchor_pt: Option<[f32; 2]> = None;
    dl.with_clip(grid, |dl| {
        dl.push_hit_rect(grid, HitTarget::Pattern(PatternHit::PianoRollBody));

        if let (Some((s0, s1)), Some((m0, m1))) =
            (view.selected_step_range, view.selected_pitch_range)
        {
            let page_end = view.page_start + view.page_steps;
            if s1 >= view.page_start && s0 < page_end && m1 >= lo && m0 <= hi {
                let cs0 = s0.max(view.page_start) - view.page_start;
                let cs1 = s1.min(page_end.saturating_sub(1)) - view.page_start;
                let bx0 = grid.x + cs0 as f32 * step_w;
                let bx1 = grid.x + (cs1 + 1) as f32 * step_w;
                let by0 = pitch_layout.y_for_midi(m1.clamp(lo, hi)).max(grid.y);
                let by1 = (pitch_layout.y_for_midi(m0.clamp(lo, hi)) + row_h).min(grid.bottom());
                if bx1 > bx0 + 1.0 && by1 > by0 + 1.0 {
                    let box_r = Rect::new(bx0, by0, bx1 - bx0, by1 - by0);
                    dl.fill(box_r, theme.translucent_tint(theme.accent.focus, 0.14));
                    draw_dashed_rect_outline(
                        dl,
                        box_r,
                        1.0,
                        theme.subtle_border(theme.accent.focus),
                        4.0,
                        3.0,
                    );
                }
            }
        }

        // 1. Pitched sibling-lane ghost capsules softly behind foreground notes.
        if ghosts_visible && !has_zones {
            let ghost_fill = theme.translucent_tint(theme.badges.pointer, 0.30);
            let ghost_border = theme.dimmed(theme.badges.pointer, 0.42);
            for gs in ghost_notes {
                if gs.midi < lo || gs.midi > hi {
                    continue;
                }
                let gx = grid.x + (gs.step_rel as f32 + gs.offset) * step_w;
                if gx >= grid.right() {
                    continue;
                }
                let gw = (step_w * gs.gate.max(0.2) - 2.0)
                    .max(5.0)
                    .min(grid.right() - gx);
                let gy = pitch_layout.y_for_midi(gs.midi) + 2.0;
                if gy + row_h < grid.y || gy > grid.bottom() {
                    continue;
                }
                let gh = (row_h - 4.0).max(3.5);
                let grect = Rect::new(gx, gy, gw, gh);
                dl.quad(
                    grect,
                    QuadStyle::solid(ghost_fill).with_radius((gh * 0.45).min(theme.radii.note)),
                );
                draw_dashed_rect_outline(dl, grect, 1.0, ghost_border, 4.0, 3.0);
            }
        }

        // 2. Smooth cubic-Bézier voice-leading splines & vertical chord pillars on melodic rolls.
        if !has_zones {
            let mut active_heads: Vec<(f32, f32, f32)> = Vec::new();
            for (i, st) in steps.iter().enumerate() {
                if !st.active || st.voices.is_empty() {
                    continue;
                }
                let sx = grid.x + i as f32 * step_w;
                let top_midi = st.voices.last().map_or(st.midi, |v| v.midi).clamp(lo, hi);
                let bot_midi = st.voices.first().map_or(st.midi, |v| v.midi).clamp(lo, hi);
                let top_y = pitch_layout.y_for_midi(top_midi) + 1.0;
                let bot_y = pitch_layout.y_for_midi(bot_midi) + row_h - 1.0;
                if st.voices.len() >= 2 && bot_y > top_y + 4.0 {
                    let pillar_col = if st.selected { active_cur_col } else { accent };
                    let wash_w = (step_w * st.gate.max(0.25) - 2.0).clamp(6.0, 20.0);
                    dl.quad(
                        Rect::new(sx + 1.0, top_y + 1.0, wash_w, bot_y - top_y - 2.0),
                        QuadStyle::solid(theme.translucent_tint(pillar_col, 0.24)).with_radius(3.0),
                    );
                    dl.quad(
                        Rect::new(sx + 2.0, top_y + 1.0, 2.5, bot_y - top_y - 2.0),
                        QuadStyle::solid(theme.dimmed(pillar_col, 0.58)).with_radius(1.2),
                    );
                }
                let lead_y = pitch_layout.y_for_midi(top_midi) + row_h * 0.5;
                let gate_w = (step_w * st.gate.max(0.25) - 2.0).max(5.0);
                active_heads.push((sx + 1.0, gate_w, lead_y));
            }
            let spline_col = theme.dimmed(accent, 0.34);
            for pair in active_heads.windows(2) {
                let (x0_start, w0, y0) = pair[0];
                let (x1, _, y1) = pair[1];
                let x0 = (x0_start + w0 * 0.85).min(x1);
                if x1 <= x0 + 2.0 && (y1 - y0).abs() < 1.5 {
                    continue;
                }
                let mx = (x0 + x1) * 0.5;
                let mut pts = Vec::with_capacity(17);
                for s in 0..=16 {
                    let t = s as f32 / 16.0;
                    let [bx, by] =
                        eval_cubic_bezier([x0, y0], [mx, y0], [mx, y1], [x1 + 1.5, y1], t);
                    pts.push((bx, by));
                }
                dl.polyline(&pts, 1.2, spline_col, 0.0, None);
            }
        }

        if !sub_notes.is_empty() {
            let occluded = compute_sub_note_label_occlusion(sub_notes, lo, hi, grid.x, step_w);
            // Draw non-focused pills first, then the single focused sub-step pill last so its border/halo sits cleanly on top.
            for pass_focused in [false, true] {
                for (ev_idx, ev) in sub_notes.iter().enumerate() {
                    if ev.focused_voice != pass_focused {
                        continue;
                    }
                    if ev.midi < lo || ev.midi > hi {
                        continue;
                    }
                    let step_meta = steps.get(ev.step_rel);
                    let is_overridden = step_meta.is_some_and(|s| s.overridden);
                    let is_inherited = step_meta.is_some_and(|s| s.inherited);
                    let sx = grid.x + (ev.step_rel as f32 + ev.offset) * step_w;
                    let ny = pitch_layout.y_for_midi(ev.midi) + 1.0;
                    if ny + row_h < grid.y || ny > grid.bottom() {
                        continue;
                    }
                    let nw = (step_w * ev.gate.max(0.18) - 1.5).max(4.0);
                    let nr = Rect::new(sx + 0.5, ny, nw, (row_h - 2.0).max(4.0));
                    let base_col = if is_overridden {
                        override_accent(view, theme)
                    } else if is_inherited {
                        theme.accent.routing
                    } else if ev.offset > 0.001 {
                        theme.substep_note_accent(accent)
                    } else {
                        accent
                    };
                    let sibling_on_cursor = ev.selected && !ev.focused_voice;
                    let hit = view.playheads.iter().any(|ph| {
                        let start = ev.step_index as f64 + f64::from(ev.offset);
                        let end = start + f64::from(ev.gate.max(0.12));
                        ph.position >= start && ph.position < end
                    });
                    let (mut fill_top, mut fill_bot, hit_border_col, label_col) =
                        theme.note_bar_colors(base_col, ev.velocity, hit, sibling_on_cursor);
                    if is_inherited && !hit {
                        fill_top = theme.dimmed(fill_top, 0.78);
                        fill_bot = theme.dimmed(fill_bot, 0.78);
                    }
                    let multi_sel = view
                        .selected_notes
                        .binary_search(&(ev.step_index, ev.midi))
                        .is_ok();
                    let (border_col, border_w, glow) = if ev.focused_voice && view.edit_mode {
                        (
                            theme.focus_ring(theme.accent.edit),
                            2.0,
                            theme.glow.edit_border.max(0.32),
                        )
                    } else if ev.focused_voice || multi_sel {
                        (
                            theme.focus_ring(theme.accent.focus),
                            2.0,
                            theme.glow.focus_border.max(0.30),
                        )
                    } else if sibling_on_cursor {
                        (theme.dimmed(theme.accent.warning_key, 0.55), 1.0, 0.0)
                    } else if hit {
                        (hit_border_col, 1.0, theme.glow.active_note)
                    } else {
                        (base_col, 0.8, 0.0)
                    };
                    if hit && theme.glow.active_note > 0.0 {
                        dl.quad_full(
                            nr.expand(3.0),
                            QuadStyle::radial_glow(
                                theme.dimmed(base_col, 0.38),
                                nr.h * 0.75,
                                theme.glow.active_note * 0.55,
                            ),
                        );
                    }
                    let note_r = (nr.h * 0.46).min(6.0);
                    if ev.gate < 0.96 && ev.offset < 0.001 && step_w >= 10.0 {
                        let slot_r = Rect::new(sx + 0.5, ny, (step_w - 1.5).max(nr.w), nr.h);
                        dl.rounded(slot_r, theme.translucent_tint(base_col, 0.14), note_r);
                    }
                    dl.quad_full(
                        nr,
                        QuadStyle::gradient(fill_top, fill_bot)
                            .with_radius(note_r)
                            .with_border(border_col, border_w)
                            .with_emissive(if hit {
                                theme.glow.active_note.max(glow)
                            } else {
                                glow
                            }),
                    );
                    if nr.w >= 10.0 && nr.h >= 7.0 {
                        draw_glass_top_sheen(dl, nr, note_r, theme.glass.highlight);
                    }
                    if nr.w >= 14.0 && nr.h >= 7.0 {
                        let dot_r = (nr.h * 0.18).clamp(1.8, 2.6);
                        let dx = nr.right() - dot_r - 2.5;
                        let dy = nr.y + nr.h * 0.5;
                        dl.rounded(
                            Rect::new(dx - dot_r, dy - dot_r, dot_r * 2.0, dot_r * 2.0),
                            theme.dimmed(theme.text.primary, 0.86),
                            dot_r,
                        );
                    }
                    if ev.primary && !occluded[ev_idx] && nr.w >= 24.0 && nr.h >= 12.0 {
                        dl.text(
                            nr.inset(3.0, 0.0),
                            &ev.note_name,
                            theme.font.small - 1.5,
                            true,
                            label_col,
                            TextAlign::Left,
                        );
                    }
                    if ev.focused_voice {
                        compose_anchor_pt = Some(compose_note_anchor(nr, grid, step_w));
                    }
                    let voice = step_meta
                        .and_then(|s| s.voices.iter().position(|v| v.midi == ev.midi))
                        .unwrap_or(0);
                    dl.push_hit_rect(
                        nr,
                        HitTarget::Pattern(PatternHit::NoteBar {
                            step: ev.step_index,
                            voice,
                            midi: ev.midi,
                        }),
                    );
                    if nr.w >= 18.0 {
                        dl.push_hit_rect(
                            Rect::new(nr.right() - 6.0, nr.y, 6.0, nr.h),
                            HitTarget::Pattern(PatternHit::NoteResizeRight {
                                step: ev.step_index,
                                voice,
                                midi: ev.midi,
                            }),
                        );
                    }
                }
            }
        } else {
            for (i, st) in steps.iter().enumerate() {
                if !st.active {
                    continue;
                }
                let sx = grid.x + i as f32 * step_w;
                let base_col = if st.overridden {
                    override_accent(view, theme)
                } else if st.inherited {
                    theme.accent.routing
                } else {
                    accent
                };
                let multi_voice = st.voices.len() > 1;
                // Draw sibling voices first, then the selected voice last so its halo always sits cleanly on top.
                for pass_selected in [false, true] {
                    for (voice_idx, v) in st.voices.iter().enumerate() {
                        if v.selected != pass_selected {
                            continue;
                        }
                        if v.midi < lo || v.midi > hi {
                            continue;
                        }
                        let ny = pitch_layout.y_for_midi(v.midi) + 1.0;
                        if ny + row_h < grid.y || ny > grid.bottom() {
                            continue;
                        }
                        let nw = (step_w * v.gate.max(0.25) - 2.0).max(5.0);
                        let nr = Rect::new(sx + 1.0, ny, nw, (row_h - 2.0).max(4.0));
                        let sibling_on_cursor = st.selected && multi_voice && !v.selected;
                        let hit = is_step_sounding(&view.playheads, st.step_index, v.gate);
                        let (mut fill_top, mut fill_bot, hit_border_col, label_col) =
                            theme.note_bar_colors(base_col, v.velocity, hit, sibling_on_cursor);
                        if st.inherited && !st.selected && !hit {
                            fill_top = theme.dimmed(fill_top, 0.78);
                            fill_bot = theme.dimmed(fill_bot, 0.78);
                        }
                        let multi_sel = view
                            .selected_notes
                            .binary_search(&(st.step_index, v.midi))
                            .is_ok();
                        let (border_col, border_w, glow) = if v.selected && view.edit_mode {
                            (
                                theme.focus_ring(theme.accent.edit),
                                2.0,
                                theme.glow.edit_border.max(0.28),
                            )
                        } else if v.selected || multi_sel {
                            (
                                theme.focus_ring(theme.accent.focus),
                                2.0,
                                theme.glow.focus_border.max(0.28),
                            )
                        } else if sibling_on_cursor {
                            (theme.dimmed(base_col, 0.75), 1.0, 0.0)
                        } else if hit {
                            (hit_border_col, 1.0, theme.glow.active_note)
                        } else {
                            (base_col, 0.8, 0.0)
                        };
                        if hit && theme.glow.active_note > 0.0 {
                            dl.quad_full(
                                nr.expand(3.0),
                                QuadStyle::radial_glow(
                                    theme.dimmed(base_col, 0.38),
                                    nr.h * 0.75,
                                    theme.glow.active_note * 0.55,
                                ),
                            );
                        }
                        let note_r = (nr.h * 0.46).min(6.0);
                        if v.gate < 0.96 && step_w >= 10.0 {
                            let slot_r = Rect::new(sx + 1.0, ny, (step_w - 2.0).max(nr.w), nr.h);
                            dl.rounded(slot_r, theme.translucent_tint(base_col, 0.14), note_r);
                        }
                        dl.quad_full(
                            nr,
                            QuadStyle::gradient(fill_top, fill_bot)
                                .with_radius(note_r)
                                .with_border(border_col, border_w)
                                .with_emissive(if hit {
                                    theme.glow.active_note.max(glow)
                                } else {
                                    glow
                                }),
                        );
                        if nr.w >= 10.0 && nr.h >= 7.0 {
                            draw_glass_top_sheen(dl, nr, note_r, theme.glass.highlight);
                        }
                        if nr.w >= 14.0 && nr.h >= 7.0 {
                            let dot_r = (nr.h * 0.18).clamp(1.8, 2.6);
                            let dx = nr.right() - dot_r - 2.5;
                            let dy = nr.y + nr.h * 0.5;
                            dl.rounded(
                                Rect::new(dx - dot_r, dy - dot_r, dot_r * 2.0, dot_r * 2.0),
                                theme.dimmed(theme.text.primary, 0.86),
                                dot_r,
                            );
                        }
                        if nr.w >= 24.0 && nr.h >= 11.0 {
                            let lbl = if v.is_root && st.conditional {
                                format!("{} {}", v.note_name, st.condition_label)
                            } else {
                                v.note_name.clone()
                            };
                            dl.text(
                                nr.inset(3.0, 0.0),
                                lbl,
                                theme.font.small - 1.5,
                                v.selected || v.is_root,
                                label_col,
                                TextAlign::Left,
                            );
                        }
                        if v.selected {
                            compose_anchor_pt = Some(compose_note_anchor(nr, grid, step_w));
                        }
                        dl.push_hit_rect(
                            nr,
                            HitTarget::Pattern(PatternHit::NoteBar {
                                step: st.step_index,
                                voice: voice_idx,
                                midi: v.midi,
                            }),
                        );
                        if nr.w >= 18.0 {
                            dl.push_hit_rect(
                                Rect::new(nr.right() - 6.0, nr.y, 6.0, nr.h),
                                HitTarget::Pattern(PatternHit::NoteResizeRight {
                                    step: st.step_index,
                                    voice: voice_idx,
                                    midi: v.midi,
                                }),
                            );
                        }
                    }
                }
            }
        }
        draw_playheads(dl, grid, view, theme);
    });

    if let Some(comp) = compose_halo {
        let note_head = compose_anchor_pt.unwrap_or_else(|| {
            let rel = comp.anchor_step_rel.unwrap_or(0);
            let cx = grid.x + (rel as f32 + comp.anchor_offset + 0.35) * step_w;
            let cy = pitch_layout.y_for_midi(comp.anchor_midi.clamp(lo, hi)) + row_h * 0.5;
            [
                cx.clamp(grid.x + 8.0, grid.right() - 8.0),
                cy.clamp(grid.y + 8.0, grid.bottom() - 8.0),
            ]
        });
        draw_phrase_compose_halo(dl, grid, comp, note_head, theme);
    }

    if tuplet_split_prompt {
        draw_tuplet_split_prompt_bar(dl, grid, theme);
    }

    // Velocity sub-lane underneath piano roll (`Phrase Bloom` lollipop velocity stems + 25/50/75% grid).
    if vel_h >= 24.0 {
        let vgrid = Rect::new(
            vel_area.x + gutter_w,
            vel_area.y + 4.0,
            (vel_area.w - gutter_w).max(1.0),
            (vel_area.h - 4.0).max(1.0),
        );
        dl.fill(vgrid, theme.surface.recessed);
        dl.text(
            Rect::new(vel_area.x + 4.0, vgrid.y, gutter_w - 8.0, vgrid.h),
            "VEL",
            theme.font.small - 1.0,
            true,
            theme.text.muted,
            TextAlign::Right,
        );
        dl.with_clip(vgrid, |dl| {
            for frac in [0.25_f32, 0.50, 0.75] {
                let ref_col = if (frac - 0.50).abs() < 0.01 {
                    theme.dimmed(theme.grid_line(false), 0.72)
                } else {
                    theme.dimmed(theme.grid_line(false), 0.40)
                };
                dl.fill(
                    Rect::new(vgrid.x, vgrid.y + vgrid.h * frac, vgrid.w, 1.0),
                    ref_col,
                );
            }
            for (i, st) in steps.iter().enumerate() {
                if st.step_index % bar_steps == 0 {
                    let gx = vgrid.x + i as f32 * step_w;
                    dl.fill(
                        Rect::new(gx, vgrid.y, 1.0, vgrid.h),
                        theme.dimmed(theme.grid_line(true), 0.55),
                    );
                }
            }
            let draw_lollipop =
                |dl: &mut DisplayList, cx: f32, vel: f32, col: Color, focused: bool, glow: f32| {
                    let head_r = if focused { 4.8 } else { 3.8 };
                    let usable_h = (vgrid.h - head_r - 4.0).max(4.0);
                    let stem_h = usable_h * vel.clamp(0.05, 1.0);
                    let head_y = vgrid.bottom() - 2.0 - stem_h;
                    dl.rounded(
                        Rect::new(cx - 1.0, head_y, 2.0, stem_h),
                        if focused {
                            col
                        } else {
                            theme.dimmed(col, 0.78)
                        },
                        1.0,
                    );
                    let glow_r = head_r * 2.0;
                    dl.quad(
                        Rect::new(cx - glow_r, head_y - glow_r, glow_r * 2.0, glow_r * 2.0),
                        QuadStyle::radial_glow(
                            theme.dimmed(col, if focused { 0.36 } else { 0.18 }),
                            glow_r,
                            0.0,
                        ),
                    );
                    dl.quad(
                        Rect::new(cx - head_r, head_y - head_r, head_r * 2.0, head_r * 2.0),
                        QuadStyle::solid(col)
                            .with_radius(head_r)
                            .with_border(
                                if focused {
                                    theme.text.primary
                                } else {
                                    theme.lit_accent(col, 0.25)
                                },
                                1.1,
                            )
                            .with_emissive(glow),
                    );
                };

            if !sub_notes.is_empty() {
                for ev in sub_notes.iter().filter(|e| e.primary) {
                    let sx = vgrid.x + (ev.step_rel as f32 + ev.offset) * step_w;
                    let cx = sx + (step_w * 0.20).clamp(3.0, 10.0);
                    let hit = view.playheads.iter().any(|ph| {
                        let start = ev.step_index as f64 + f64::from(ev.offset);
                        let end = start + f64::from(ev.gate.max(0.12));
                        ph.position >= start && ph.position < end
                    });
                    let (col, glow) = if ev.focused_voice {
                        (active_cur_col, 0.36)
                    } else if hit {
                        (
                            theme.lit_accent(accent, 0.24),
                            theme.glow.active_note * 0.85,
                        )
                    } else if ev.selected {
                        (theme.dimmed(theme.accent.warning_key, 0.72), 0.14)
                    } else if ev.offset > 0.001 {
                        (theme.substep_note_accent(accent), 0.10)
                    } else {
                        (accent, 0.10)
                    };
                    draw_lollipop(dl, cx, ev.velocity, col, ev.focused_voice, glow);
                    let voice = steps
                        .get(ev.step_rel)
                        .and_then(|s| s.voices.iter().position(|v| v.midi == ev.midi))
                        .unwrap_or(0);
                    let col_w = (step_w * 0.36).max(10.0);
                    let col_x = (cx - col_w * 0.5).max(vgrid.x);
                    dl.push_hit_rect(
                        Rect::new(col_x, vgrid.y, col_w, vgrid.h),
                        HitTarget::Pattern(PatternHit::VelocityStem {
                            step: ev.step_index,
                            voice,
                        }),
                    );
                }
            } else {
                for (i, st) in steps.iter().enumerate() {
                    if !st.active {
                        continue;
                    }
                    let sx = vgrid.x + i as f32 * step_w;
                    let cx = sx + step_w * 0.5;
                    let (voice_idx, voice_vel) = if st.selected {
                        st.voices
                            .iter()
                            .enumerate()
                            .find(|(_, v)| v.selected)
                            .map_or((0, st.velocity), |(vi, v)| (vi, v.velocity))
                    } else {
                        (0, st.velocity)
                    };
                    let hit = is_step_sounding(&view.playheads, st.step_index, st.gate);
                    let col = if st.selected {
                        active_cur_col
                    } else if hit {
                        theme.lit_accent(accent, 0.24)
                    } else {
                        accent
                    };
                    let glow = if hit {
                        theme.glow.active_note * 0.85
                    } else if st.selected {
                        0.32
                    } else {
                        0.10
                    };
                    draw_lollipop(dl, cx, voice_vel, col, st.selected, glow);
                    dl.push_hit_rect(
                        Rect::new(sx, vgrid.y, step_w, vgrid.h),
                        HitTarget::Pattern(PatternHit::VelocityStem {
                            step: st.step_index,
                            voice: voice_idx,
                        }),
                    );
                }
            }
            draw_playheads(dl, vgrid, view, theme);
        });
    }
}

struct PhraseComposeHaloGeometry {
    rcx: f32,
    rcy: f32,
    ring_rx: f32,
    ring_ry: f32,
    dur_rect: Rect,
    petal_rects: Vec<Rect>,
    top_lines: Vec<String>,
}

/// Anchor the `Phrase Bloom` continuation halo near the focused note's write-tail (where the
/// next note continues) when visible in `grid`, or near the note head when a multi-bar sustained
/// note extends off the right edge of the current piano-roll page.
fn compose_note_anchor(nr: Rect, grid: Rect, step_w: f32) -> [f32; 2] {
    let anchor_x = if nr.w <= step_w * 2.5 {
        nr.right().min(nr.x + nr.w * 0.75)
    } else if nr.right() <= grid.right() - 8.0 {
        nr.right()
    } else {
        (nr.x + step_w * 0.65).max(grid.x + 8.0)
    };
    [
        anchor_x.clamp(grid.x + 8.0, (grid.right() - 8.0).max(grid.x + 8.0)),
        nr.center()[1].clamp(grid.y + 8.0, (grid.bottom() - 8.0).max(grid.y + 8.0)),
    ]
}

fn compute_phrase_compose_halo_geometry(
    pitch_grid: Rect,
    comp: &ComposeContinuationView,
    note_head: [f32; 2],
    theme: &Theme,
) -> PhraseComposeHaloGeometry {
    let safe_roll = pitch_grid.inset(4.0, 4.0);
    let ph = 26.0_f32
        .min((pitch_grid.h * 0.20).max(20.0))
        .min((safe_roll.h * 0.24).max(18.0));
    let top_fz = (theme.font.small - 1.0).max(8.5);
    let sub_fz = (theme.font.small - 2.5).max(7.5);
    let top_cw = theme.char_width(top_fz);
    let sub_cw = theme.char_width(sub_fz);

    let ring_ry = 86.0_f32
        .min((safe_roll.h - ph - 8.0).max(40.0) * 0.48)
        .max(38.0);
    let ring_rx = (ring_ry * 1.75 + 28.0)
        .min((safe_roll.w * 0.30).max(88.0))
        .max(ring_ry + 18.0);

    let pad_x = (ring_rx + 78.0).min(safe_roll.w * 0.48);
    let pad_y = (ring_ry + ph * 0.55 + 4.0).min(safe_roll.h * 0.48);
    let rcx = note_head[0].clamp(
        (safe_roll.x + pad_x).min(safe_roll.center()[0]),
        (safe_roll.right() - pad_x).max(safe_roll.center()[0]),
    );
    let rcy = note_head[1].clamp(
        (safe_roll.y + pad_y).min(safe_roll.center()[1]),
        (safe_roll.bottom() - pad_y).max(safe_roll.center()[1]),
    );

    let dur_txt = &comp.dur_label;
    let dur_font = (theme.font.small - 2.0).max(8.5);
    let dur_w = (dur_txt.chars().count() as f32 * theme.char_width(dur_font) + 12.0).max(34.0);
    let dur_rect = Rect::new(rcx - dur_w * 0.5, rcy - 8.5, dur_w, 17.0);

    let mut rects: Vec<Rect> = Vec::with_capacity(comp.petals.len());
    let mut top_lines: Vec<String> = Vec::with_capacity(comp.petals.len());
    let max_pw = (safe_roll.w * 0.22).clamp(72.0, 104.0);

    for petal in &comp.petals {
        let top_txt = format!("[{}] {}", petal.key, petal.preview_label);
        let w_top = top_txt.chars().count() as f32 * top_cw;
        let w_sub = petal.label.chars().count() as f32 * sub_cw;
        let pw = (w_top.max(w_sub) + 12.0).clamp(66.0, max_pw);
        let rad = petal.angle_deg.to_radians();
        let cos_a = rad.cos();
        let sin_a = rad.sin();
        let ax = rcx + ring_rx * cos_a;
        let ay = rcy + ring_ry * sin_a;
        let raw_x = if cos_a > 0.25 {
            ax - pw * 0.22
        } else if cos_a < -0.25 {
            ax - pw * 0.78
        } else {
            ax - pw * 0.50
        };
        let px = raw_x.clamp(safe_roll.x, (safe_roll.right() - pw).max(safe_roll.x));
        let py = (ay - ph * 0.5).clamp(safe_roll.y, (safe_roll.bottom() - ph).max(safe_roll.y));
        rects.push(Rect::new(px, py, pw, ph));
        top_lines.push(top_txt);
    }

    let head_clear = Rect::new(note_head[0] - 14.0, note_head[1] - 8.0, 28.0, 16.0);
    let center_clear = dur_rect.expand(4.0);
    let gap = 3.0_f32;

    for _ in 0..14 {
        for i in 0..rects.len() {
            for avoid in [center_clear, head_clear] {
                let inter = rects[i].intersect(avoid);
                if !inter.is_empty() {
                    let dx_norm = inter.w / rects[i].w.max(1.0);
                    let dy_norm = inter.h / rects[i].h.max(1.0);
                    if dx_norm <= dy_norm {
                        let sign = if rects[i].center()[0] < avoid.center()[0] {
                            -1.0
                        } else {
                            1.0
                        };
                        let pw = rects[i].w;
                        rects[i].x = (rects[i].x + sign * (inter.w + 3.0))
                            .clamp(safe_roll.x, (safe_roll.right() - pw).max(safe_roll.x));
                    } else {
                        let sign = if rects[i].center()[1] < avoid.center()[1] {
                            -1.0
                        } else {
                            1.0
                        };
                        rects[i].y = (rects[i].y + sign * (inter.h + 3.0))
                            .clamp(safe_roll.y, (safe_roll.bottom() - ph).max(safe_roll.y));
                    }
                }
            }

            for j in (i + 1)..rects.len() {
                let a = rects[i];
                let b = rects[j];
                let ox = (a.right().min(b.right()) - a.x.max(b.x)) + gap;
                let oy = (a.bottom().min(b.bottom()) - a.y.max(b.y)) + gap;
                if ox > 0.0 && oy > 0.0 {
                    let avg_w = 0.5 * (a.w + b.w).max(1.0);
                    let avg_h = 0.5 * (a.h + b.h).max(1.0);
                    let y_pinned = (a.y <= safe_roll.y + 0.5
                        && b.bottom() >= safe_roll.bottom() - 0.5)
                        || (b.y <= safe_roll.y + 0.5 && a.bottom() >= safe_roll.bottom() - 0.5)
                        || (a.y <= safe_roll.y + 0.5 && b.y <= safe_roll.y + 0.5)
                        || (a.bottom() >= safe_roll.bottom() - 0.5
                            && b.bottom() >= safe_roll.bottom() - 0.5);
                    let prefer_x = y_pinned || (ox / avg_w) <= (oy / avg_h) * 1.15;
                    if prefer_x {
                        let push = ox * 0.55;
                        let sign = if a.center()[0] <= b.center()[0] {
                            -1.0
                        } else {
                            1.0
                        };
                        rects[i].x = (a.x + sign * push)
                            .clamp(safe_roll.x, (safe_roll.right() - a.w).max(safe_roll.x));
                        rects[j].x = (b.x - sign * push)
                            .clamp(safe_roll.x, (safe_roll.right() - b.w).max(safe_roll.x));
                    } else {
                        let push = oy * 0.55;
                        let sign = if a.center()[1] <= b.center()[1] {
                            -1.0
                        } else {
                            1.0
                        };
                        rects[i].y = (a.y + sign * push)
                            .clamp(safe_roll.y, (safe_roll.bottom() - ph).max(safe_roll.y));
                        rects[j].y = (b.y - sign * push)
                            .clamp(safe_roll.y, (safe_roll.bottom() - ph).max(safe_roll.y));
                    }
                }
            }
        }
    }

    PhraseComposeHaloGeometry {
        rcx,
        rcy,
        ring_rx,
        ring_ry,
        dur_rect,
        petal_rects: rects,
        top_lines,
    }
}

fn draw_phrase_compose_halo(
    dl: &mut DisplayList,
    pitch_grid: Rect,
    comp: &ComposeContinuationView,
    note_head: [f32; 2],
    theme: &Theme,
) {
    if pitch_grid.w < 160.0 || pitch_grid.h < 72.0 || comp.petals.is_empty() {
        return;
    }
    let geom = compute_phrase_compose_halo_geometry(pitch_grid, comp, note_head, theme);
    let rcx = geom.rcx;
    let rcy = geom.rcy;

    dl.with_clip(pitch_grid, |dl| {
        let aura_r = geom.ring_rx.max(geom.ring_ry) * 1.05;
        dl.quad(
            Rect::new(rcx - aura_r, rcy - aura_r, aura_r * 2.0, aura_r * 2.0),
            QuadStyle::radial_glow(theme.dimmed(theme.accent.edit, 0.10), aura_r, 0.0),
        );

        if (rcx - note_head[0]).hypot(rcy - note_head[1]) > 6.0 {
            draw_dashed_segment(
                dl,
                note_head,
                [rcx, rcy],
                1.2,
                theme.dimmed(theme.accent.edit, 0.68),
                4.0,
                3.5,
                0.0,
            );
        }

        let dash_count = 36usize;
        let dash_step = TAU / dash_count as f32;
        let dash_arc = dash_step * 0.45;
        let orbit_col = theme.dimmed(theme.accent.edit, 0.42);
        for i in 0..dash_count {
            let a0 = i as f32 * dash_step;
            let a1 = a0 + dash_arc;
            dl.polyline(
                &[
                    (
                        rcx + geom.ring_rx * 0.88 * a0.cos(),
                        rcy + geom.ring_ry * 0.92 * a0.sin(),
                    ),
                    (
                        rcx + geom.ring_rx * 0.88 * a1.cos(),
                        rcy + geom.ring_ry * 0.92 * a1.sin(),
                    ),
                ],
                1.1,
                orbit_col,
                0.0,
                None,
            );
        }

        // Center duration badge pill (`1/16`, `1/12T`, `3/16.`).
        let dur_txt = &comp.dur_label;
        let dur_font = (theme.font.small - 2.0).max(8.5);
        let dur_rect = geom.dur_rect;
        let (dbg, dborder, dfg) = theme.pill_colors(theme.accent.edit, true);
        dl.panel(dur_rect, dbg, dborder, 8.5, 1.0, 0.12);
        dl.text(
            dur_rect,
            dur_txt.as_str(),
            dur_font,
            true,
            dfg,
            TextAlign::Center,
        );

        let top_fz = (theme.font.small - 1.0).max(8.5);
        let sub_fz = (theme.font.small - 2.5).max(7.5);
        let rects = &geom.petal_rects;
        let ph = rects.first().map_or(24.0, |r| r.h);
        let top_lines = &geom.top_lines;
        let colors: Vec<Color> = comp
            .petals
            .iter()
            .map(|petal| match petal.degree_delta {
                None => theme.badges.bypass,
                Some(0) => theme.accent.focus,
                Some(1 | 2) => theme.accent.routing,
                Some(4 | -4) => theme.accent.playhead,
                Some(d) if d >= 7 => theme.accent.modulation,
                Some(_) => theme.accent.edit,
            })
            .collect();

        for (idx, pr) in rects.iter().enumerate() {
            let [pcx, pcy] = pr.center();
            let dx = pcx - rcx;
            let dy = pcy - rcy;
            let len = dx.hypot(dy);
            if len > 20.0 {
                let ux = dx / len;
                let uy = dy / len;
                dl.polyline(
                    &[(rcx + ux * 18.0, rcy + uy * 18.0), (pcx, pcy)],
                    0.95,
                    theme.dimmed(colors[idx], 0.24),
                    0.0,
                    None,
                );
            }
        }

        let top_h = (ph * 0.52).max(12.0);
        let sub_h = (ph - top_h - 1.0).max(9.0);
        for (idx, ((petal, pr), top_txt)) in comp
            .petals
            .iter()
            .zip(rects.iter())
            .zip(top_lines.iter())
            .enumerate()
        {
            let pcol = colors[idx];
            // Quiet neutral frosted capsule with semantic accent signaled via subtle dot + subtitle.
            dl.quad_full(
                *pr,
                QuadStyle::gradient(theme.surface.overlay, theme.surface.recessed)
                    .with_radius(8.5)
                    .with_border(theme.border.hairline, 1.0),
            );
            dl.rounded(
                Rect::new(pr.x + 5.0, pr.y + (pr.h - 4.0) * 0.5, 4.0, 4.0),
                pcol,
                2.0,
            );
            dl.text(
                Rect::new(pr.x + 11.0, pr.y + 1.5, (pr.w - 15.0).max(8.0), top_h),
                top_txt,
                top_fz,
                true,
                theme.text.primary,
                TextAlign::Center,
            );
            dl.text(
                Rect::new(pr.x + 11.0, pr.y + top_h, (pr.w - 15.0).max(8.0), sub_h),
                petal.label,
                sub_fz,
                false,
                theme.dimmed(pcol, 0.90),
                TextAlign::Center,
            );
            dl.push_hit_rect(*pr, HitTarget::Pattern(PatternHit::ComposePetal(idx)));
        }
    });
}

fn draw_tuplet_split_prompt_bar(dl: &mut DisplayList, pitch_grid: Rect, theme: &Theme) {
    if pitch_grid.w < 200.0 || pitch_grid.h < 48.0 {
        return;
    }
    let entries: [(Option<u8>, &str, &str); 5] = [
        (Some(2), "2", "÷2"),
        (Some(3), "3", "÷3 ╰3╯"),
        (Some(4), "4", "÷4"),
        (Some(5), "5", "÷5 ╰5╯"),
        (None, "Esc", "Cancel"),
    ];
    let prefix = "Split into Tuplet:";
    let fz = (theme.font.small - 0.5).max(9.5);
    let cw = theme.char_width(fz);
    let pref_w = prefix.chars().count() as f32 * cw + 6.0;
    let mut content_w = 24.0 + pref_w + 6.0;
    for (_, key_lbl, desc) in entries {
        let kw = (key_lbl.chars().count() as f32 * cw + 10.0).max(18.0);
        let dw = desc.chars().count() as f32 * cw + 6.0;
        content_w += kw + dw + 8.0;
    }
    let bar_w = content_w.min((pitch_grid.w - 16.0).max(180.0));
    let bar_h = 30.0;
    let bx = pitch_grid.x + (pitch_grid.w - bar_w) * 0.5;
    let by = (pitch_grid.bottom() - bar_h - 10.0).max(pitch_grid.y + 6.0);
    let bar_rect = Rect::new(bx, by, bar_w, bar_h);

    dl.with_clip(pitch_grid, |dl| {
        dl.quad_full(
            bar_rect,
            QuadStyle::gradient(theme.surface.overlay, theme.surface.recessed)
                .with_radius(bar_h * 0.5)
                .with_border(theme.accent.edit, 1.4)
                .with_emissive(theme.glow.edit_border * 0.45),
        );
        dl.push_hit_rect(bar_rect, HitTarget::Pattern(PatternHit::TupletBackdrop));

        let mut cx = bar_rect.x + 12.0;
        dl.text(
            Rect::new(cx, bar_rect.y, pref_w, bar_rect.h),
            prefix,
            fz,
            true,
            theme.accent.warning_key,
            TextAlign::Left,
        );
        cx += pref_w + 6.0;

        for (divisor, key_lbl, desc) in entries {
            let is_cancel = divisor.is_none();
            let kcol = if is_cancel {
                theme.badges.bypass
            } else {
                theme.accent.edit
            };
            let kw = (key_lbl.chars().count() as f32 * cw + 10.0).max(18.0);
            let dw = desc.chars().count() as f32 * cw + 6.0;
            if cx + kw + dw > bar_rect.right() - 8.0 {
                break;
            }
            let tag_r = Rect::new(cx, bar_rect.y + 5.0, kw, bar_rect.h - 10.0);
            let (tbg, tborder, tfg) = theme.pill_colors(kcol, !is_cancel);
            dl.panel(tag_r, tbg, tborder, theme.radii.badge, 1.0, 0.0);
            dl.text(tag_r, key_lbl, fz - 1.0, true, tfg, TextAlign::Center);
            dl.text(
                Rect::new(cx + kw + 3.0, bar_rect.y, dw, bar_rect.h),
                desc,
                fz,
                !is_cancel,
                if is_cancel {
                    theme.text.muted
                } else {
                    theme.text.primary
                },
                TextAlign::Left,
            );
            let opt_rect = Rect::new(cx - 2.0, bar_rect.y + 2.0, kw + dw + 6.0, bar_rect.h - 4.0);
            dl.push_hit_rect(
                opt_rect,
                HitTarget::Pattern(PatternHit::TupletOption(divisor)),
            );
            cx += kw + dw + 8.0;
        }
    });
}

/// Compute per-event label occlusion flags for fractional sub-step notes in `O(N)` time by
/// bucketing visible notes per pitch row and sweeping each row once for focused overlaps and
/// once in reverse for strictly-later onset overlaps.
fn compute_sub_note_label_occlusion(
    sub_notes: &[cadence_app::view::SubStepNoteView],
    lo: u8,
    hi: u8,
    grid_x: f32,
    step_w: f32,
) -> Vec<bool> {
    let mut occluded = vec![false; sub_notes.len()];
    if sub_notes.len() < 2 || lo > hi {
        return occluded;
    }
    let pitch_count = usize::from(hi - lo) + 1;
    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); pitch_count];
    for (idx, ev) in sub_notes.iter().enumerate() {
        if ev.midi >= lo && ev.midi <= hi {
            buckets[usize::from(ev.midi - lo)].push(idx);
        }
    }

    let note_x_span = |ev: &cadence_app::view::SubStepNoteView| -> (f32, f32) {
        let sx = grid_x + (ev.step_rel as f32 + ev.offset) * step_w;
        let w = (step_w * ev.gate.max(0.18) - 1.5).max(4.0);
        (sx, sx + w)
    };
    let mut focused_intervals: Vec<(f32, f32)> = Vec::new();

    for bucket in &mut buckets {
        if bucket.len() < 2 {
            continue;
        }
        let already_sorted = bucket.windows(2).all(|w| {
            let a = &sub_notes[w[0]];
            let b = &sub_notes[w[1]];
            (a.step_rel, a.offset.to_bits()) <= (b.step_rel, b.offset.to_bits())
        });
        if !already_sorted {
            bucket.sort_unstable_by_key(|&idx| {
                let ev = &sub_notes[idx];
                (ev.step_rel, ev.offset.to_bits())
            });
        }

        // 1. Forward pass: collect & merge focused-voice x-intervals, then check non-focused notes
        //    against them in a single monotonic two-pointer sweep.
        focused_intervals.clear();
        for &idx in bucket.iter() {
            let ev = &sub_notes[idx];
            if ev.focused_voice {
                let (fsx, fend) = note_x_span(ev);
                if let Some(last) = focused_intervals.last_mut() {
                    if fsx <= last.1 {
                        last.1 = last.1.max(fend);
                    } else {
                        focused_intervals.push((fsx, fend));
                    }
                } else {
                    focused_intervals.push((fsx, fend));
                }
            }
        }
        if !focused_intervals.is_empty() {
            let mut fi = 0usize;
            for &idx in bucket.iter() {
                let ev = &sub_notes[idx];
                if ev.focused_voice {
                    continue;
                }
                let (sx, _) = note_x_span(ev);
                while fi < focused_intervals.len() && focused_intervals[fi].1 <= sx {
                    fi += 1;
                }
                if fi < focused_intervals.len() && focused_intervals[fi].0 < sx + 22.0 {
                    occluded[idx] = true;
                }
            }
        }

        // 2. Reverse pass over equal-(step_rel, offset) runs: track minimum x among strictly-later
        //    notes on the same pitch row.
        let mut min_later_sx = f32::INFINITY;
        let mut i = bucket.len();
        while i > 0 {
            let run_end = i;
            let key = (
                sub_notes[bucket[run_end - 1]].step_rel,
                sub_notes[bucket[run_end - 1]].offset.to_bits(),
            );
            let mut run_start = run_end - 1;
            while run_start > 0 {
                let prev = &sub_notes[bucket[run_start - 1]];
                if (prev.step_rel, prev.offset.to_bits()) == key {
                    run_start -= 1;
                } else {
                    break;
                }
            }
            let mut run_min_sx = f32::INFINITY;
            for &idx in &bucket[run_start..run_end] {
                let ev = &sub_notes[idx];
                let (sx, _) = note_x_span(ev);
                run_min_sx = run_min_sx.min(sx);
                if !ev.focused_voice && min_later_sx < sx + 22.0 {
                    occluded[idx] = true;
                }
            }
            min_later_sx = min_later_sx.min(run_min_sx);
            i = run_start;
        }
    }

    occluded
}

fn override_accent(view: &PatternDeckView, theme: &Theme) -> Color {
    if view.is_variation {
        theme.badges.variation
    } else {
        theme.accent.modulation
    }
}

fn step_event_badge_color(st: &cadence_app::view::PatternNoteStep, theme: &Theme) -> Color {
    if st.probability < 0.999 {
        theme.accent.warning_key
    } else if st.retrigger > 1 {
        theme.accent.modulation
    } else {
        theme.badges.variation
    }
}

fn is_step_sounding(playheads: &[PatternPlayhead], step: usize, gate: f32) -> bool {
    let s = step as f64;
    let e = s + f64::from(gate.max(0.25));
    playheads.iter().any(|p| p.position >= s && p.position < e)
}

fn draw_rhythm_pads(
    dl: &mut DisplayList,
    area: Rect,
    view: &PatternDeckView,
    steps: &[cadence_app::view::PatternRhythmStep],
    accent: Color,
    theme: &Theme,
) {
    let info_bar_h = if area.h >= 96.0 { 22.0 } else { 0.0 };
    let (info_bar, pads_area) = area.split_top(info_bar_h);
    if info_bar_h >= 18.0 {
        let step_active = steps.iter().find(|s| s.selected).is_some_and(|s| s.active);
        let state_lbl = if step_active { "Hit" } else { "Rest" };
        let is_literal_rhythm = view.editable_literal;
        let cue = if is_literal_rhythm {
            "Click / X toggle hit · R edit"
        } else if !view.sources.is_empty() {
            "Click source to open · Q → Freeze"
        } else {
            "R edit · Q → Freeze"
        };
        let readout = format!(
            "STEP {:02}/{:02}  ·  {state_lbl}  ·  {cue}",
            view.cursor + 1,
            view.period
        );
        let (pill_lbl, pill_w) = if is_literal_rhythm {
            ("RHYTHM", 68.0)
        } else if !view.sources.is_empty() {
            ("DERIVED", 72.0)
        } else {
            ("EUCLIDEAN", 82.0)
        };
        let pill_col = if is_literal_rhythm {
            accent
        } else {
            theme.accent.focus
        };
        let bar_rect = Rect::new(info_bar.x, info_bar.y, info_bar.w, info_bar.h - 2.0);
        draw_pattern_sub_header(
            dl,
            bar_rect,
            &PatternSubHeader {
                readout: &readout,
                emphasized: step_active,
                pill_label: pill_lbl,
                pill_w,
                pill_color: pill_col,
            },
            theme,
        );
    }

    let grid = pads_area.inset(4.0, 10.0);
    let n = steps.len().max(1);
    let step_w = grid.w / n as f32;
    let pad_h = (grid.h * 0.52).clamp(28.0, 72.0);
    let pad_y = grid.y + (grid.h - pad_h) * 0.45;

    let beat_steps = view.steps_per_beat.max(1);
    for (i, st) in steps.iter().enumerate() {
        let sx = grid.x + i as f32 * step_w;
        let is_beat = st.step_index % beat_steps == 0;
        let pad_gap = if is_beat && i > 0 { 4.0 } else { 2.0 };
        let r = Rect::new(
            sx + pad_gap,
            pad_y,
            (step_w - pad_gap - 2.0).max(6.0),
            pad_h,
        );
        let hit = is_step_sounding(&view.playheads, st.step_index, 1.0);
        let in_span = view
            .selected_step_range
            .is_some_and(|(s0, s1)| st.step_index >= s0 && st.step_index <= s1);
        let pad_sel = st.selected || in_span;
        let sel_col = theme.focus_ring(theme.accent.focus);
        let (fill_top, fill_bot, border, glow) = if st.active {
            let base = if hit {
                theme.lit_accent(accent, 0.26)
            } else {
                theme.dimmed(accent, 0.84)
            };
            (
                theme.lit_accent(base, 0.16),
                theme.shaded_accent(base, 0.82),
                if pad_sel { sel_col } else { accent },
                if hit { theme.glow.active_note } else { 0.18 },
            )
        } else {
            (
                if in_span {
                    theme.tint_surface(theme.accent.focus, 0.22)
                } else {
                    theme.surface.elevated
                },
                theme.surface.recessed,
                if pad_sel {
                    sel_col
                } else if is_beat {
                    theme.grid_line(true)
                } else {
                    theme.border.subtle
                },
                0.0,
            )
        };
        if st.active && hit && theme.glow.active_note > 0.0 {
            dl.quad_full(
                r.expand(4.0),
                QuadStyle::radial_glow(
                    theme.dimmed(accent, 0.40),
                    theme.radii.pill + 4.0,
                    theme.glow.active_note * 0.65,
                ),
            );
        }
        dl.quad_full(
            r,
            QuadStyle::gradient(fill_top, fill_bot)
                .with_radius(theme.radii.pill)
                .with_border(border, if pad_sel { 2.0 } else { 1.0 })
                .with_emissive(glow),
        );
        if st.active {
            draw_glass_top_sheen(dl, r, 4.0, theme.glass.highlight);
        }
        dl.push_hit_rect(
            r,
            HitTarget::Pattern(PatternHit::RhythmPad {
                step: st.step_index,
            }),
        );
        dl.text(
            Rect::new(r.x, r.bottom() + 4.0, r.w, 16.0),
            format!("{:02}", st.step_index + 1),
            theme.font.small - 1.0,
            st.selected || is_beat,
            if st.selected {
                sel_col
            } else {
                theme.text.muted
            },
            TextAlign::Center,
        );
    }
    draw_playheads(
        dl,
        Rect::new(grid.x, pad_y - 6.0, grid.w, pad_h + 12.0),
        view,
        theme,
    );
}

struct ValueCurveData<'a> {
    unit: ValueUnit,
    mode_label: &'a str,
    range: (f32, f32),
    curve: &'a [(f64, f32)],
    points: &'a [(f64, f32)],
    cursor_value: f32,
    cursor_authored: bool,
}

fn draw_value_curve(
    dl: &mut DisplayList,
    area: Rect,
    view: &PatternDeckView,
    data: &ValueCurveData<'_>,
    accent: Color,
    theme: &Theme,
) {
    let ValueCurveData {
        unit,
        mode_label,
        range,
        curve,
        points,
        cursor_value,
        cursor_authored,
    } = *data;
    let info_bar_h = if area.h >= 84.0 { 22.0 } else { 0.0 };
    let (info_row, plot_outer) = area.split_top(info_bar_h);
    if info_bar_h >= 18.0 {
        let unit_lbl = if unit == ValueUnit::Degrees {
            "DEGREES"
        } else {
            "NORMALIZED 0–1"
        };
        let val_lbl = if unit == ValueUnit::Degrees {
            format!("{cursor_value:+.0} deg")
        } else {
            format!("{:.1}%", cursor_value * 100.0)
        };
        let (readout, pill_lbl, pill_w, pill_col) = if view.editable_literal {
            let point_state = if cursor_authored {
                "authored"
            } else {
                "interpolated"
            };
            (
                format!(
                    "{unit_lbl} · {mode_label} · step {} = {val_lbl} ({point_state}) · Drag breakpoint · E exact · X del",
                    view.cursor + 1
                ),
                "VALUES",
                68.0,
                accent,
            )
        } else if !view.sources.is_empty() {
            (
                format!(
                    "{unit_lbl} · {mode_label} · step {} = {val_lbl} · Click source to open · Q → Freeze",
                    view.cursor + 1
                ),
                "DERIVED",
                72.0,
                theme.accent.focus,
            )
        } else {
            (
                format!(
                    "{unit_lbl} · {mode_label} · step {} = {val_lbl} · R edit · Q → Freeze",
                    view.cursor + 1
                ),
                "SEEDED",
                68.0,
                theme.accent.focus,
            )
        };
        let bar_rect = Rect::new(info_row.x, info_row.y, info_row.w, info_row.h - 2.0);
        draw_pattern_sub_header(
            dl,
            bar_rect,
            &PatternSubHeader {
                readout: &readout,
                emphasized: view.editable_literal && cursor_authored,
                pill_label: pill_lbl,
                pill_w,
                pill_color: pill_col,
            },
            theme,
        );
    }

    let plot_frame = plot_outer.inset(6.0, 4.0);
    if plot_frame.is_empty() {
        return;
    }
    let y_axis_w = if plot_frame.w >= 170.0 {
        theme.scale_px(36.0).clamp(32.0, 48.0)
    } else {
        0.0
    };
    let ruler_h = if plot_frame.h >= 68.0 {
        theme.scale_px(17.0).clamp(14.0, 22.0)
    } else {
        0.0
    };
    let plot = Rect::new(
        plot_frame.x + y_axis_w,
        plot_frame.y + ruler_h,
        (plot_frame.w - y_axis_w).max(0.0),
        (plot_frame.h - ruler_h).max(0.0),
    );
    if plot.is_empty() {
        return;
    }
    const VALUE_CANVAS_INSET_X: f32 = 6.0;
    const VALUE_CANVAS_INSET_Y: f32 = 8.0;
    let (lo, hi) = range;
    let span = (hi - lo).max(1e-4);
    let count = view.page_steps.max(1) as f64;
    let inner_x0 = plot.x + VALUE_CANVAS_INSET_X;
    let inner_w = (plot.w - VALUE_CANVAS_INSET_X * 2.0).max(1.0);
    let map_x = |rel: f64| inner_x0 + (rel / count) as f32 * inner_w;
    let map_y = |v: f32| {
        let norm = ((v - lo) / span).clamp(0.0, 1.0);
        plot.bottom() - VALUE_CANVAS_INSET_Y - norm * (plot.h - VALUE_CANVAS_INSET_Y * 2.0)
    };

    // Left Y-axis reference ticks (`100%` / `50%` / `0%`, or degree extrema / midpoint).
    if y_axis_w > 0.0 {
        let axis_font = (theme.font.small - 2.0).max(8.0);
        let fmt_tick = |v: f32| -> String {
            if unit == ValueUnit::Degrees {
                if v.abs() < 0.05 {
                    "0".into()
                } else {
                    format!("{v:+.0}")
                }
            } else {
                format!("{:.0}%", v * 100.0)
            }
        };
        let mid_v = if lo < 0.0 && hi > 0.0 {
            0.0
        } else {
            lo + span * 0.5
        };
        let tick_h = (axis_font + 3.0).max(11.0);
        for (v, bold) in [(hi, false), (mid_v, true), (lo, false)] {
            let ty = (map_y(v) - tick_h * 0.5).clamp(plot.y, (plot.bottom() - tick_h).max(plot.y));
            dl.text(
                Rect::new(plot_frame.x, ty, (y_axis_w - 4.0).max(16.0), tick_h),
                fmt_tick(v),
                axis_font,
                bold,
                if bold {
                    theme.text.secondary
                } else {
                    theme.text.muted
                },
                TextAlign::Right,
            );
        }
    }

    // Top step ruler (`01..16` with adaptive stride so labels stay legible across zoom levels).
    if ruler_h > 0.0 {
        let ruler_rect = Rect::new(plot.x, plot_frame.y, plot.w, ruler_h);
        dl.with_clip(ruler_rect, |dl| {
            dl.push_hit_rect(
                Rect::new(inner_x0, ruler_rect.y, inner_w, ruler_rect.h),
                HitTarget::Pattern(PatternHit::StepRuler),
            );
            let step_w = inner_w / view.page_steps.max(1) as f32;
            let bar_steps = view.steps_per_bar.max(1);
            let beat_steps = view.steps_per_beat.max(1);
            let ruler_font = (theme.font.small - 2.0).max(8.0);
            let min_lbl_w = theme.char_width(ruler_font) * 2.4 + 4.0;
            let stride = if step_w >= min_lbl_w {
                1
            } else if step_w * 2.0 >= min_lbl_w {
                2
            } else if step_w * beat_steps as f32 >= min_lbl_w {
                beat_steps
            } else {
                bar_steps
            };
            for step in 0..view.page_steps {
                let abs_step = view.page_start + step;
                let is_cur = abs_step == view.cursor;
                let is_bar = abs_step.is_multiple_of(bar_steps);
                let is_beat = abs_step.is_multiple_of(beat_steps);
                if !is_cur && !step.is_multiple_of(stride) && !is_bar {
                    continue;
                }
                let sx = map_x(step as f64);
                let lbl_w = (step_w * stride as f32).max(min_lbl_w);
                let col = if is_cur {
                    theme.accent.focus
                } else if is_bar {
                    theme.text.secondary
                } else if is_beat {
                    theme.text.muted
                } else {
                    theme.dimmed(theme.text.muted, 0.72)
                };
                dl.text(
                    Rect::new(
                        sx,
                        ruler_rect.y,
                        lbl_w.min(ruler_rect.right() - sx),
                        ruler_h,
                    ),
                    format!("{:02}", abs_step + 1),
                    ruler_font,
                    is_cur || is_bar,
                    col,
                    TextAlign::Left,
                );
            }
        });
    }

    dl.quad_full(
        plot,
        QuadStyle::gradient(theme.surface.recessed, theme.surface.canvas)
            .with_radius(theme.radii.pill)
            .with_border(theme.border.subtle, 1.0),
    );

    dl.with_clip(plot, |dl| {
        let hit_bounds = plot.inset(VALUE_CANVAS_INSET_X, VALUE_CANVAS_INSET_Y);
        dl.push_hit_rect(
            if hit_bounds.is_empty() {
                plot
            } else {
                hit_bounds
            },
            HitTarget::Pattern(PatternHit::ValueCanvas),
        );

        // Subtle horizontal 50% midpoint graticule.
        dl.fill(
            Rect::new(plot.x, map_y(lo + span * 0.5), plot.w, 1.0),
            theme.dimmed(theme.grid_line(false), 0.50),
        );

        // Beat & bar vertical lines & zero line.
        let bar_steps = view.steps_per_bar.max(1);
        let beat_steps = view.steps_per_beat.max(1);
        for step in (0..=view.page_steps).step_by(beat_steps) {
            let abs_step = view.page_start + step;
            let x = map_x(step as f64);
            dl.fill(
                Rect::new(x, plot.y, 1.0, plot.h),
                if abs_step.is_multiple_of(bar_steps) {
                    theme.grid_line(true)
                } else {
                    theme.border.grid_beat
                },
            );
        }
        if lo < 0.0 && hi > 0.0 {
            dl.fill(
                Rect::new(plot.x, map_y(0.0), plot.w, 1.0),
                theme.grid_line(true),
            );
        }

        if let Some((s0, s1)) = view.selected_step_range {
            let page_end = view.page_start + view.page_steps;
            if s1 >= view.page_start && s0 < page_end {
                let cs0 = s0.max(view.page_start) - view.page_start;
                let cs1 = s1.min(page_end.saturating_sub(1)) - view.page_start;
                let sx0 = map_x(cs0 as f64);
                let sx1 = map_x((cs1 + 1) as f64);
                if sx1 > sx0 + 1.0 {
                    dl.panel(
                        Rect::new(sx0, plot.y + 2.0, sx1 - sx0, (plot.h - 4.0).max(2.0)),
                        theme.translucent_tint(theme.accent.focus, 0.14),
                        theme.subtle_border(theme.accent.focus),
                        2.0,
                        1.0,
                        0.04,
                    );
                }
            }
        }

        // Cursor column marker.
        if view.cursor >= view.page_start && view.cursor < view.page_start + view.page_steps {
            let cx = map_x((view.cursor - view.page_start) as f64);
            dl.rounded_glow(
                Rect::new(cx, plot.y, 1.5, plot.h),
                theme.dimmed(theme.accent.focus, 0.55),
                0.0,
                0.0,
            );
        }

        // Smooth GPU polyline + translucent area fill.
        let pts: Vec<(f32, f32)> = curve.iter().map(|&(rx, v)| (map_x(rx), map_y(v))).collect();
        let base_y = if lo < 0.0 && hi > 0.0 {
            map_y(0.0)
        } else {
            plot.bottom() - 8.0
        };
        dl.polyline(&pts, 2.0, accent, theme.glow.scope, Some((base_y, 0.20)));

        // Authored breakpoint diamonds (or subtler sampled markers on derived/seeded value curves).
        let cursor_rel = view.cursor as f64 - view.page_start as f64;
        for &(rx, v) in points {
            let px = map_x(rx);
            let py = map_y(v);
            let abs_step = (view.page_start as f64 + rx).round() as usize;
            let in_span = view
                .selected_step_range
                .is_some_and(|(s0, s1)| abs_step >= s0 && abs_step <= s1);
            let is_cur = (rx - cursor_rel).abs() < 0.01 || in_span;
            let is_lit = view.playheads.iter().any(|ph| {
                let abs_pos = view.page_start as f64 + rx;
                (ph.position - abs_pos).abs() < 0.75
            });
            let (rad, fill, border, glow) = if view.editable_literal {
                if is_cur {
                    (
                        5.5,
                        theme.accent.focus,
                        theme.text.primary,
                        if is_lit {
                            theme.glow.active_note.max(0.50)
                        } else {
                            0.45
                        },
                    )
                } else if is_lit {
                    (
                        5.0,
                        theme.lit_accent(accent, 0.24),
                        theme.text.primary,
                        theme.glow.active_note,
                    )
                } else {
                    (4.5, accent, theme.text.primary, 0.35)
                }
            } else if is_cur {
                (4.2, theme.accent.focus, theme.text.primary, 0.30)
            } else if is_lit {
                (
                    4.0,
                    theme.lit_accent(accent, 0.22),
                    theme.text.primary,
                    theme.glow.active_note * 0.8,
                )
            } else {
                (3.0, theme.dimmed(accent, 0.75), theme.border.subtle, 0.12)
            };
            if is_cur || is_lit {
                dl.quad_full(
                    Rect::new(px - rad * 2.0, py - rad * 2.0, rad * 4.0, rad * 4.0),
                    QuadStyle::radial_glow(theme.dimmed(fill, 0.45), rad * 2.0, glow * 0.65),
                );
            }
            // Faceted geometric diamond outline + crisp glowing core.
            let core_sz = (rad * 1.15).max(3.5);
            dl.quad_full(
                Rect::new(px - core_sz * 0.5, py - core_sz * 0.5, core_sz, core_sz),
                QuadStyle::gradient(
                    theme.lit_accent(fill, 0.25),
                    theme.shaded_accent(fill, 0.80),
                )
                .with_radius(core_sz * 0.28)
                .with_emissive(glow),
            );
            dl.stroke_pts(
                &[
                    [px, py - rad],
                    [px + rad, py],
                    [px, py + rad],
                    [px - rad, py],
                    [px, py - rad],
                ],
                if is_cur || is_lit { 1.5 } else { 1.15 },
                border,
                glow * 0.65,
            );
            let step_idx = (view.page_start as f64 + rx).round().max(0.0) as usize;
            dl.push_hit_circle(
                [px, py],
                9.0,
                HitTarget::Pattern(PatternHit::ValuePoint { index: step_idx }),
            );
        }

        draw_playheads(dl, plot, view, theme);

        // Live playhead intersection beads riding along the value curve.
        if curve.len() >= 2 {
            let start = view.page_start as f64;
            for ph in &view.playheads {
                let rel = ph.position - start;
                if rel < 0.0 || rel > count {
                    continue;
                }
                if let Some(val) = sample_curve_linear(curve, rel) {
                    let px = map_x(rel);
                    let py = map_y(val);
                    let pcol = playhead_color(ph.kind, theme);
                    dl.quad_full(
                        Rect::new(px - 8.0, py - 8.0, 16.0, 16.0),
                        QuadStyle::radial_glow(
                            theme.dimmed(pcol, 0.50),
                            8.0,
                            theme.glow.playhead * 0.75,
                        ),
                    );
                    dl.panel(
                        Rect::new(px - 3.0, py - 3.0, 6.0, 6.0),
                        theme.lit_accent(pcol, 0.30),
                        theme.text.primary,
                        3.0,
                        1.0,
                        theme.glow.playhead,
                    );
                }
            }
        }
    });
}

fn sample_curve_linear(curve: &[(f64, f32)], rel: f64) -> Option<f32> {
    if curve.is_empty() {
        return None;
    }
    if rel <= curve[0].0 {
        return Some(curve[0].1);
    }
    let last = *curve.last()?;
    if rel >= last.0 {
        return Some(last.1);
    }
    let idx = curve.partition_point(|&(x, _)| x < rel);
    let (x0, y0) = curve[idx.saturating_sub(1)];
    let (x1, y1) = curve[idx.min(curve.len() - 1)];
    let dx = x1 - x0;
    if dx.abs() < 1e-6 {
        Some(y1)
    } else {
        let t = ((rel - x0) / dx) as f32;
        Some(y0 + (y1 - y0) * t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::{PatternNoteStep, PatternRhythmStep, PatternSourceChip};

    fn base_pattern_view(
        kind_label: &'static str,
        scope_label: &str,
        editable_literal: bool,
        is_placement_scope: bool,
        content: PatternContentView,
    ) -> PatternDeckView {
        PatternDeckView {
            empty: false,
            node_id: Some(1),
            name: "Test Pat".into(),
            kind_label: kind_label.into(),
            scope_label: scope_label.into(),
            editable_literal,
            is_variation: false,
            bypassed: false,
            pointer_count: 1,
            is_placement_scope,
            zoom: 1.0,
            period: 16,
            steps_per_bar: 16,
            steps_per_beat: 4,
            page_start: 0,
            page_steps: 16,
            cursor: 0,
            edit_mode: false,
            selected_voice: 0,
            voice_readout: None,
            focused: true,
            root_note: "C4".into(),
            scale_name: "Minor",
            scale_short_name: "min",
            root_pc: 0,
            prefers_flats: false,
            scale_pcs: [true; 12],
            playback_status: "∥ PAUSED".into(),
            playheads: Vec::new(),
            sources: Vec::new(),
            consumers: Vec::new(),
            source_previews: Vec::new(),
            selected_step_range: None,
            selected_pitch_range: None,
            selected_notes: Vec::new(),
            pitch_viewport_locked: false,
            material_tree: None,
            transform_stage: None,
            content,
        }
    }

    fn empty_notes_content() -> PatternContentView {
        let steps = (0..16)
            .map(|i| PatternNoteStep {
                step_index: i,
                active: false,
                midi: 60,
                note_name: "C4".into(),
                velocity: 0.8,
                gate: 0.5,
                chord: Vec::new(),
                voices: Vec::new(),
                chord_symbol: None,
                overridden: false,
                inherited: false,
                conditional: false,
                condition_label: String::new(),
                event_count: 0,
                probability: 1.0,
                retrigger: 1,
                event_badge: None,
                selected: i == 0,
            })
            .collect();
        PatternContentView::Notes {
            steps,
            sub_notes: Vec::new(),
            ghost_notes: Vec::new(),
            ghosts_visible: true,
            compose_halo: None,
            tuplet_split_prompt: false,
            pitch_range: (55, 74),
            zone_labels: Vec::new(),
        }
    }

    fn rhythm_content() -> PatternContentView {
        let steps = (0..16)
            .map(|i| PatternRhythmStep {
                step_index: i,
                active: i % 4 == 0,
                selected: i == 0,
            })
            .collect();
        PatternContentView::Rhythm { steps }
    }

    fn values_content(cursor_authored: bool) -> PatternContentView {
        PatternContentView::Values {
            unit: ValueUnit::Normalized,
            mode: cadence_core::params::ValueMode::Ramp,
            range: (0.0, 1.0),
            curve: vec![(0.0, 0.25), (8.0, 0.75), (16.0, 0.25)],
            points: vec![(0.0, 0.25), (8.0, 0.75)],
            cursor_value: 0.25,
            cursor_authored,
        }
    }

    #[test]
    fn notes_sub_header_shows_bloom_toggle_only_on_editable_scopes_and_derived_tag_otherwise() {
        let theme = Theme::cadence_dark();
        let area = Rect::new(0.0, 0.0, 960.0, 360.0);

        let literal = base_pattern_view(
            "Notes",
            "SHARED DEFINITION",
            true,
            false,
            empty_notes_content(),
        );
        let mut dl_lit = DisplayList::new(960.0, 360.0, 1.0);
        draw_pattern(&mut dl_lit, area, &literal, UiModeKind::Normal, &theme);
        assert_eq!(dl_lit.current_clip(), dl_lit.viewport);
        assert!(dl_lit.base.texts.iter().any(|t| t.text == "Bloom"));
        assert!(dl_lit.base.texts.iter().any(|t| t.text.contains("Ghosts")));
        assert!(!dl_lit
            .base
            .texts
            .iter()
            .any(|t| t.text == "P" || t.text == "L" || t.text == "R"));

        let mut literal_edit = literal;
        literal_edit.edit_mode = true;
        let mut dl_edit = DisplayList::new(960.0, 360.0, 1.0);
        draw_pattern(
            &mut dl_edit,
            area,
            &literal_edit,
            UiModeKind::Compose,
            &theme,
        );
        assert!(dl_edit.base.texts.iter().any(|t| t.text == "● Bloom"));

        // 2. Variation pattern shows Bloom toggle plus step delta/event badges.
        let mut var_steps = match empty_notes_content() {
            PatternContentView::Notes { steps, .. } => steps,
            _ => unreachable!(),
        };
        var_steps[0].active = true;
        var_steps[0].overridden = true;
        var_steps[0].event_count = 2;
        var_steps[0].event_badge = Some("×2".into());
        var_steps[4].active = true;
        var_steps[4].inherited = true;
        var_steps[4].probability = 0.6;
        var_steps[4].event_badge = Some("?60%".into());
        var_steps[8].active = false;
        var_steps[8].overridden = true;
        let mut variation = base_pattern_view(
            "Variation",
            "VARIATION",
            false,
            false,
            PatternContentView::Notes {
                steps: var_steps,
                sub_notes: Vec::new(),
                ghost_notes: Vec::new(),
                ghosts_visible: true,
                compose_halo: None,
                tuplet_split_prompt: false,
                pitch_range: (55, 74),
                zone_labels: Vec::new(),
            },
        );
        variation.is_variation = true;
        variation.pointer_count = 3;
        let mut dl_var = DisplayList::new(960.0, 360.0, 1.0);
        draw_pattern(&mut dl_var, area, &variation, UiModeKind::Normal, &theme);
        assert_eq!(dl_var.current_clip(), dl_var.viewport);
        assert!(dl_var.base.texts.iter().any(|t| t.text == "Bloom"));
        assert!(dl_var.base.texts.iter().any(|t| t.text.contains("×3")));
        assert!(dl_var.base.texts.iter().any(|t| t.text.contains("Δ ×2")));
        assert!(dl_var.base.texts.iter().any(|t| t.text == "?60%"));
        assert!(dl_var.base.texts.iter().any(|t| t.text == "Δ⊘"));

        // 3. Derived Transpose pattern hides Bloom toggle and shows `DERIVED` badge + `BYP`.
        let mut derived = base_pattern_view(
            "Transpose",
            "SHARED DEFINITION",
            false,
            false,
            empty_notes_content(),
        );
        derived.sources.push(PatternSourceChip {
            id: 2,
            name: "Lead".into(),
            kind_label: "Notes".into(),
            bypassed: true,
            selected: true,
        });
        let mut dl_drv = DisplayList::new(960.0, 360.0, 1.0);
        draw_pattern(&mut dl_drv, area, &derived, UiModeKind::Normal, &theme);
        assert_eq!(dl_drv.current_clip(), dl_drv.viewport);
        assert!(dl_drv.base.texts.iter().any(|t| t.text == "DERIVED"));
        assert!(!dl_drv.base.texts.iter().any(|t| t.text == "Bloom"));
        assert!(dl_drv.base.texts.iter().any(|t| t.text.contains("BYP")));

        let placed = base_pattern_view(
            "Transpose",
            "CUSTOM LABEL",
            false,
            true,
            empty_notes_content(),
        );
        let mut dl_pl = DisplayList::new(960.0, 360.0, 1.0);
        draw_pattern(&mut dl_pl, area, &placed, UiModeKind::Normal, &theme);
        assert_eq!(dl_pl.current_clip(), dl_pl.viewport);
        assert!(dl_pl.base.texts.iter().any(|t| t.text == "Bloom"));
    }

    #[test]
    fn rhythm_sub_header_shows_toggle_cue_for_literal_rhythm_and_non_literal_cues_otherwise() {
        let theme = Theme::cadence_dark();
        let area = Rect::new(0.0, 0.0, 960.0, 320.0);

        let literal_rhythm =
            base_pattern_view("Rhythm", "SHARED DEFINITION", true, false, rhythm_content());
        let mut dl_r = DisplayList::new(960.0, 320.0, 1.0);
        draw_pattern(&mut dl_r, area, &literal_rhythm, UiModeKind::Normal, &theme);
        assert_eq!(dl_r.current_clip(), dl_r.viewport);
        assert!(dl_r
            .base
            .texts
            .iter()
            .any(|t| t.text.contains("Click / X toggle hit · R edit")));
        assert!(!dl_r
            .base
            .texts
            .iter()
            .any(|t| t.text.contains("o add note")));

        let euclid = base_pattern_view(
            "Euclidean",
            "SHARED DEFINITION",
            false,
            false,
            rhythm_content(),
        );
        let mut dl_e = DisplayList::new(960.0, 320.0, 1.0);
        draw_pattern(&mut dl_e, area, &euclid, UiModeKind::Normal, &theme);
        assert_eq!(dl_e.current_clip(), dl_e.viewport);
        assert!(dl_e
            .base
            .texts
            .iter()
            .any(|t| t.text.contains("R edit · Q → Freeze")));
        assert!(!dl_e
            .base
            .texts
            .iter()
            .any(|t| t.text.contains("toggle hit")));
    }

    #[test]
    fn values_sub_header_shows_edit_cue_for_literal_and_non_literal_cues_for_derived_and_seeded() {
        let theme = Theme::cadence_dark();
        let area = Rect::new(0.0, 0.0, 960.0, 320.0);

        let literal_vals = base_pattern_view(
            "Values",
            "SHARED DEFINITION",
            true,
            false,
            values_content(true),
        );
        let mut dl_lit = DisplayList::new(960.0, 320.0, 1.0);
        draw_pattern(&mut dl_lit, area, &literal_vals, UiModeKind::Normal, &theme);
        assert_eq!(dl_lit.current_clip(), dl_lit.viewport);
        assert!(dl_lit
            .base
            .texts
            .iter()
            .any(|t| t.text.contains("(authored)") && t.text.contains("Drag breakpoint")));
        assert!(dl_lit.base.texts.iter().any(|t| t.text == "VALUES"));

        let mut derived_vals = base_pattern_view(
            "Shift",
            "SHARED DEFINITION",
            false,
            false,
            values_content(false),
        );
        derived_vals.sources.push(PatternSourceChip {
            id: 2,
            name: "Cutoff".into(),
            kind_label: "Values".into(),
            bypassed: false,
            selected: true,
        });
        let mut dl_drv = DisplayList::new(960.0, 320.0, 1.0);
        draw_pattern(&mut dl_drv, area, &derived_vals, UiModeKind::Normal, &theme);
        assert_eq!(dl_drv.current_clip(), dl_drv.viewport);
        assert!(dl_drv
            .base
            .texts
            .iter()
            .any(|t| t.text.contains("Click source to open · Q → Freeze")));
        assert!(dl_drv.base.texts.iter().any(|t| t.text == "DERIVED"));
        assert!(!dl_drv
            .base
            .texts
            .iter()
            .any(|t| t.text.contains("(authored)")));

        let seeded_vals = base_pattern_view(
            "SeededValues",
            "SHARED DEFINITION",
            false,
            false,
            values_content(false),
        );
        let mut dl_seed = DisplayList::new(960.0, 320.0, 1.0);
        draw_pattern(&mut dl_seed, area, &seeded_vals, UiModeKind::Normal, &theme);
        assert_eq!(dl_seed.current_clip(), dl_seed.viewport);
        assert!(dl_seed
            .base
            .texts
            .iter()
            .any(|t| t.text.contains("R edit · Q → Freeze")));
        assert!(dl_seed.base.texts.iter().any(|t| t.text == "SEEDED"));
    }

    #[test]
    fn kit_notes_roll_renders_y_axis_zone_labels_without_overlapping_step_01_and_balanced_clips() {
        let theme = Theme::cadence_dark();
        let area = Rect::new(0.0, 0.0, 960.0, 360.0);

        let steps = (0..16)
            .map(|i| PatternNoteStep {
                step_index: i,
                active: i == 0,
                midi: 36,
                note_name: "C2".into(),
                velocity: 0.9,
                gate: 0.5,
                chord: Vec::new(),
                voices: if i == 0 {
                    vec![cadence_app::view::PatternVoiceView {
                        midi: 36,
                        note_name: "C2".into(),
                        velocity: 0.9,
                        gate: 0.5,
                        is_root: true,
                        selected: true,
                    }]
                } else {
                    Vec::new()
                },
                chord_symbol: None,
                overridden: false,
                inherited: false,
                conditional: false,
                condition_label: String::new(),
                event_count: usize::from(i == 0),
                probability: 1.0,
                retrigger: 1,
                event_badge: None,
                selected: i == 0,
            })
            .collect();
        let kit_content = PatternContentView::Notes {
            steps,
            sub_notes: Vec::new(),
            ghost_notes: Vec::new(),
            ghosts_visible: false,
            compose_halo: None,
            tuplet_split_prompt: false,
            pitch_range: (35, 48),
            zone_labels: vec![
                (36, "Kick".into()),
                (38, "Snare".into()),
                (39, "Clap".into()),
                (42, "CH".into()),
                (46, "OH".into()),
            ],
        };
        let kit_view = base_pattern_view("Notes", "DEFINITION", true, false, kit_content);
        let mut dl_kit = DisplayList::new(960.0, 360.0, 1.0);
        draw_pattern(&mut dl_kit, area, &kit_view, UiModeKind::Normal, &theme);
        assert_eq!(dl_kit.current_clip(), dl_kit.viewport);

        let step_01 = dl_kit
            .base
            .texts
            .iter()
            .find(|t| t.text == "01")
            .expect("step 01 header");
        for expected in ["Kick", "Snare", "Clap", "CH", "OH"] {
            let run = dl_kit
                .base
                .texts
                .iter()
                .find(|t| t.text.contains(expected))
                .unwrap_or_else(|| panic!("expected Y-axis label containing {expected}"));
            assert!(
                run.rect.right() <= step_01.rect.x,
                "Y-axis label '{}' (right={}) must stay strictly left of step 01 (x={})",
                run.text,
                run.rect.right(),
                step_01.rect.x
            );
        }

        // Standard chromatic synth piano roll keeps its narrower gutter (step 01 starts further left).
        let synth_view =
            base_pattern_view("Notes", "DEFINITION", true, false, empty_notes_content());
        let mut dl_synth = DisplayList::new(960.0, 360.0, 1.0);
        draw_pattern(&mut dl_synth, area, &synth_view, UiModeKind::Normal, &theme);
        assert_eq!(dl_synth.current_clip(), dl_synth.viewport);
        let synth_step_01 = dl_synth
            .base
            .texts
            .iter()
            .find(|t| t.text == "01")
            .expect("synth step 01 header");
        assert!(
            step_01.rect.x > synth_step_01.rect.x + 20.0,
            "Kit gutter must widen relative to chromatic synth gutter (kit x={}, synth x={})",
            step_01.rect.x,
            synth_step_01.rect.x
        );
    }

    #[test]
    fn synth_notes_step_header_gutter_stays_single_line_and_clipped_for_long_scales() {
        let theme = Theme::cadence_dark();
        let area = Rect::new(0.0, 0.0, 960.0, 360.0);

        for (root, scale, expected) in [
            ("D4", "Harmonic Minor", "D4 HMn"),
            ("F♯4", "Harmonic Minor", "F♯4 HMn"),
            ("C4", "Minor", "C4 Min"),
        ] {
            let mut view =
                base_pattern_view("Notes", "DEFINITION", true, false, empty_notes_content());
            view.root_note = root.into();
            view.scale_name = scale;
            let intervals = cadence_core::music::named_scale(scale).expect("named scale");
            view.scale_short_name = cadence_core::music::scale_short_label(&intervals);
            let mut dl = DisplayList::new(960.0, 360.0, 1.0);
            draw_pattern(&mut dl, area, &view, UiModeKind::Normal, &theme);
            assert_eq!(dl.current_clip(), dl.viewport);

            let step_01 = dl
                .base
                .texts
                .iter()
                .find(|t| t.text == "01")
                .expect("step 01 header");
            let hdr = dl
                .base
                .texts
                .iter()
                .find(|t| t.text == expected)
                .unwrap_or_else(|| {
                    panic!(
                        "expected compact single-line scale header {expected:?}, got {:?}",
                        dl.base
                            .texts
                            .iter()
                            .map(|t| t.text.as_str())
                            .collect::<Vec<_>>()
                    )
                });
            let rendered_w = hdr.text.chars().count() as f32 * theme.char_width(hdr.size);
            assert!(
                rendered_w <= hdr.rect.w,
                "header {expected:?} ({rendered_w:.1}px) must fit on one line inside {:.1}px",
                hdr.rect.w
            );
            assert!(
                hdr.clip.right() <= step_01.rect.x,
                "header clip right ({}) must remain strictly left of step 01 ({})",
                hdr.clip.right(),
                step_01.rect.x
            );
            assert!(
                !dl.base
                    .texts
                    .iter()
                    .any(|t| t.text == format!("{root} {scale}")),
                "unwrapped full scale label must not be emitted into narrow 48px gutter"
            );
        }
    }

    #[test]
    fn linear_sub_note_occlusion_matches_all_pairs_reference_across_dense_chords_and_focus() {
        use cadence_app::view::SubStepNoteView;

        let make_ev = |step_rel: usize, offset: f32, midi: u8, gate: f32, focused_voice: bool| {
            SubStepNoteView {
                step_rel,
                step_index: step_rel,
                offset,
                midi,
                note_name: cadence_core::music::note_name(midi),
                velocity: 0.85,
                gate,
                primary: true,
                selected: focused_voice,
                focused_voice,
            }
        };

        // Unsorted mix of focused voices, tight retriggers, exact onset ties, wide spacing, and multiple pitches.
        let sub_notes = vec![
            make_ev(1, 0.25, 60, 0.5, false),
            make_ev(0, 0.0, 60, 0.9, false),
            make_ev(0, 0.5, 60, 0.5, true), // focused covers (0, 0.0) and (0, 0.75) on midi 60
            make_ev(0, 0.75, 60, 0.25, false),
            make_ev(0, 0.0, 60, 0.4, false), // tie with (0, 0.0), covered by focused (0, 0.5)
            make_ev(2, 0.0, 60, 0.5, false), // far enough right: unobstructed
            make_ev(0, 0.0, 64, 0.5, false),
            make_ev(0, 0.25, 64, 0.5, false), // strictly later on midi 64, within 22px -> occludes (0, 0.0)
            make_ev(0, 0.25, 64, 0.5, false), // tie at (0, 0.25): neither occludes the other
            make_ev(4, 0.0, 64, 0.5, false),  // distant -> unobstructed
        ];
        let grid_x = 48.0;
        let step_w = 32.0;

        let fast = compute_sub_note_label_occlusion(&sub_notes, 55, 72, grid_x, step_w);
        let brute: Vec<bool> = sub_notes
            .iter()
            .map(|ev| {
                let sx = grid_x + (ev.step_rel as f32 + ev.offset) * step_w;
                !ev.focused_voice
                    && sub_notes.iter().any(|other| {
                        if other.midi != ev.midi {
                            return false;
                        }
                        let other_sx = grid_x + (other.step_rel as f32 + other.offset) * step_w;
                        let other_w = (step_w * other.gate.max(0.18) - 1.5).max(4.0);
                        let covers = other_sx < sx + 22.0 && other_sx + other_w > sx;
                        covers
                            && (other.focused_voice
                                || (other.step_rel, other.offset.to_bits())
                                    > (ev.step_rel, ev.offset.to_bits()))
                    })
            })
            .collect();
        assert_eq!(fast, brute, "O(N) occlusion must match all-pairs reference");
        assert!(!fast[2], "focused note must never be occluded");
        assert!(
            fast[1],
            "earlier note overlapped by focused must be occluded"
        );
        assert!(
            fast[6],
            "earlier note overlapped by later retrigger must be occluded"
        );
        assert!(
            !fast[7] && !fast[8],
            "equal-onset ties must not occlude each other"
        );
        assert!(!fast[5] && !fast[9], "spaced notes must remain visible");
    }

    #[test]
    fn phrase_bloom_compose_halo_tuplet_prompt_chords_and_ghosts_emit_balanced_clips_and_hits() {
        let theme = Theme::cadence_dark();
        let area = Rect::new(0.0, 0.0, 960.0, 420.0);
        let mut steps = match empty_notes_content() {
            PatternContentView::Notes { steps, .. } => steps,
            _ => unreachable!(),
        };
        steps[0].active = true;
        steps[0].midi = 60;
        steps[0].chord_symbol = Some("Cmaj7".into());
        steps[0].voices = vec![
            cadence_app::view::PatternVoiceView {
                midi: 60,
                note_name: "C4".into(),
                velocity: 0.85,
                gate: 1.0,
                is_root: true,
                selected: true,
            },
            cadence_app::view::PatternVoiceView {
                midi: 64,
                note_name: "E4".into(),
                velocity: 0.85,
                gate: 1.0,
                is_root: false,
                selected: false,
            },
            cadence_app::view::PatternVoiceView {
                midi: 67,
                note_name: "G4".into(),
                velocity: 0.85,
                gate: 1.0,
                is_root: false,
                selected: false,
            },
            cadence_app::view::PatternVoiceView {
                midi: 71,
                note_name: "B4".into(),
                velocity: 0.85,
                gate: 1.0,
                is_root: false,
                selected: false,
            },
        ];
        let petals: Vec<cadence_app::view::ComposePetalView> =
            cadence_app::phrase_bloom::COMPOSE_PETAL_SPECS
                .iter()
                .map(|s| cadence_app::view::ComposePetalView {
                    key: s.key,
                    angle_deg: s.angle_deg,
                    label: s.label,
                    degree_delta: s.degree_delta,
                    preview_label: if s.degree_delta.is_some() {
                        "Dm7".into()
                    } else {
                        "Rest".into()
                    },
                    target_pitches: vec![62, 65, 69, 72],
                })
                .collect();
        let content = PatternContentView::Notes {
            steps,
            sub_notes: Vec::new(),
            ghost_notes: vec![GhostNoteView {
                step_rel: 4,
                offset: 0.0,
                midi: 55,
                gate: 2.0,
                lane_id: 99,
            }],
            ghosts_visible: true,
            compose_halo: Some(ComposeContinuationView {
                anchor_step_rel: Some(0),
                anchor_offset: 0.0,
                anchor_midi: 60,
                dur_ticks: 240,
                dur_label: "1/16".into(),
                dotted: false,
                petals,
            }),
            tuplet_split_prompt: true,
            pitch_range: (52, 76),
            zone_labels: Vec::new(),
        };
        let mut pat = base_pattern_view("Notes", "SHARED DEFINITION", true, false, content);
        pat.edit_mode = true;
        pat.voice_readout = Some("Voice 1/4 · C4 · len 1.00 · vel 85%".into());

        let mut dl = DisplayList::new(960.0, 420.0, 1.0);
        draw_pattern(&mut dl, area, &pat, UiModeKind::Compose, &theme);
        assert_eq!(dl.current_clip(), dl.viewport);
        assert!(dl.base.texts.iter().any(|t| t.text.contains("Cmaj7")));
        for idx in 0..9 {
            assert!(
                dl.hits
                    .find_target(HitTarget::Pattern(PatternHit::ComposePetal(idx)))
                    .is_some(),
                "expected ComposePetal({idx}) hit target"
            );
        }
        for div in [Some(2), Some(3), Some(4), Some(5), None] {
            assert!(
                dl.hits
                    .find_target(HitTarget::Pattern(PatternHit::TupletOption(div)))
                    .is_some(),
                "expected TupletOption({div:?}) hit target"
            );
        }
        assert!(dl
            .hits
            .find_target(HitTarget::Pattern(PatternHit::GhostsToggle))
            .is_some());
        assert!(dl
            .hits
            .find_target(HitTarget::Pattern(PatternHit::ComposeToggle))
            .is_some());

        // Verify all 9 `Phrase Bloom` petals and center duration badge separate without overlap
        // across left, center, and right edge anchors even on a compact 145px-tall split roll.
        let compact_roll = Rect::new(44.0, 64.0, 1180.0, 145.0);
        let petals: Vec<cadence_app::view::ComposePetalView> =
            cadence_app::phrase_bloom::COMPOSE_PETAL_SPECS
                .iter()
                .map(|s| cadence_app::view::ComposePetalView {
                    key: s.key,
                    angle_deg: s.angle_deg,
                    label: s.label,
                    degree_delta: s.degree_delta,
                    preview_label: if s.degree_delta.is_some() {
                        "G#dim".into()
                    } else {
                        "Rest".into()
                    },
                    target_pitches: vec![68, 71, 74],
                })
                .collect();
        let comp = ComposeContinuationView {
            anchor_step_rel: Some(0),
            anchor_offset: 0.0,
            anchor_midi: 60,
            dur_ticks: 240,
            dur_label: "1/16".into(),
            dotted: false,
            petals,
        };
        for anchor_x in [
            compact_roll.x + 12.0,
            compact_roll.center()[0],
            compact_roll.right() - 12.0,
        ] {
            let geom = compute_phrase_compose_halo_geometry(
                compact_roll,
                &comp,
                [anchor_x, compact_roll.center()[1]],
                &theme,
            );
            for (i, r) in geom.petal_rects.iter().enumerate() {
                assert!(
                    r.x >= compact_roll.x
                        && r.right() <= compact_roll.right()
                        && r.y >= compact_roll.y
                        && r.bottom() <= compact_roll.bottom(),
                    "anchor_x={anchor_x} petal {i} escaped roll: {r:?}"
                );
                assert!(
                    r.intersect(geom.dur_rect).is_empty(),
                    "anchor_x={anchor_x} petal {i} overlapped center duration badge: {r:?} vs {:?}",
                    geom.dur_rect
                );
                for (j, other) in geom.petal_rects.iter().enumerate().skip(i + 1) {
                    let inter = r.intersect(*other);
                    assert!(
                        inter.w <= 0.5 || inter.h <= 0.5,
                        "anchor_x={anchor_x} petals {i} & {j} overlap: {inter:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn notes_pitch_gutter_width_scales_proportionally_across_ui_scales() {
        use crate::metrics::{FontFamily, UiMetrics};

        let viewport = Rect::new(0.0, 0.0, 1440.0, 900.0);
        let theme_at = |scale: f32| {
            let ui = UiMetrics::for_family(viewport, scale, FontFamily::default());
            Theme::cadence_dark().with_font_tokens(ui.font)
        };

        let t85 = theme_at(0.85);
        let t100 = theme_at(1.00);
        let t150 = theme_at(1.50);

        let area_w = 640.0;
        let melodic_85 = notes_pitch_gutter_width(area_w, false, &t85);
        let melodic_100 = notes_pitch_gutter_width(area_w, false, &t100);
        let melodic_150 = notes_pitch_gutter_width(area_w, false, &t150);
        assert_eq!(melodic_85, 41.0);
        assert_eq!(melodic_100, 48.0);
        assert_eq!(melodic_150, 72.0);
        assert!(melodic_85 < melodic_100 && melodic_100 < melodic_150);

        let kit_85 = notes_pitch_gutter_width(area_w, true, &t85);
        let kit_100 = notes_pitch_gutter_width(area_w, true, &t100);
        let kit_150 = notes_pitch_gutter_width(area_w, true, &t150);
        assert_eq!(kit_85, 70.0);
        assert_eq!(kit_100, 82.0);
        assert_eq!(kit_150, 123.0);
        assert!(kit_85 < kit_100 && kit_100 < kit_150);
    }
}
