//! GPU Pattern deck: zoomable Notes piano roll + velocity sub-lane, glowing Rhythm step pads,
//! antialiased GPU Values curves with breakpoint diamonds, Derived source chips, and smooth
//! color-coded multi-use playheads.
use crate::chrome::{deck_tab_bar_height, draw_deck_frame, DeckFrameSpec};
use crate::decks::material_rack::{
    draw_material_monitors, draw_material_patchbay, draw_material_rack_mode_bar,
    draw_material_side_inputs_bar, draw_material_stage_strip, draw_material_trace_ribbon,
};
use crate::display::{trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitTarget, PatternHit};
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{
    draw_dashed_rect_outline, draw_dashed_segment, draw_glass_top_sheen, eval_cubic_bezier,
};
use crate::widgets::rotary_dial::{draw_rotary_dial, RotaryDialSpec};
use cadence_app::layout::{MaterialRackTab, TileId};
use cadence_app::view::{
    midi_note_str_in_key, ComposeContinuationView, GhostNoteView, PatternContentView,
    PatternDeckView, PatternPlayhead, PlaybackUse, TransformStageView, UiModeKind, ValueUnit,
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
        let max_row_h = (base_row_h * 2.5).max(48.0);
        let row_h = (base_row_h * vz).clamp(5.0, max_row_h);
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
    draw_pattern_with_zoom_and_scroll(dl, area, view, TileId(1), 1.0, 0, mode, theme);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_pattern_with_zoom_and_scroll(
    dl: &mut DisplayList,
    area: Rect,
    view: &PatternDeckView,
    tile_id: TileId,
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
    let title = if view.empty {
        "MATERIAL RACK".to_string()
    } else if let Some(mr) = &view.material_rack {
        format!("MATERIAL RACK  ·  {}", mr.output_name)
    } else {
        format!("MATERIAL RACK  ·  {}", view.name)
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
        let zoom = if let Some(patchbay) = view
            .material_rack
            .as_ref()
            .and_then(|rack| rack.patchbay.as_ref())
        {
            patchbay
                .viewport
                .zoom_badge()
                .unwrap_or_else(|| "100%".into())
        } else if (v_zoom - 1.0).abs() > 0.02 {
            format!("{} · V {:.0}%", view.zoom_label(), v_zoom * 100.0)
        } else {
            view.zoom_label()
        };
        format!(
            "{} · {}{ptr_tag}{byp_tag} · {} steps · zoom {zoom} · {}",
            view.kind_label, view.scope_label, view.period, view.playback_status
        )
    };
    let inner = draw_deck_frame(
        dl,
        area,
        &DeckFrameSpec {
            title: &title,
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
                let pill_h = theme.scale_px(22.0).min(prompt.h);
                let pill_w = theme.scale_px(110.0).min(prompt.w);
                let pill = Rect::new(prompt.x, prompt.y, pill_w, pill_h);
                let (pbg, pbdr, pfg) = theme.pill_colors(theme.accent.focus, true);
                dl.panel(
                    pill,
                    pbg,
                    pbdr,
                    theme.radii.pill,
                    theme.stroke.hairline,
                    theme.glow.active,
                );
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
                        "No material selected",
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

        // ── Material Rack Header: `[Panel | Patchbay]` + `[Uses N]` + `[Trace]` + Edit Scope + `[Fork]` + `[+ New]`
        if let Some(mr) = &view.material_rack {
            let tab_h = deck_tab_bar_height(theme);
            if content_area.h >= tab_h + theme.scale_px(56.0) {
                let (tab_bar, rest) = content_area.split_top(tab_h);
                content_area = rest;
                draw_material_rack_mode_bar(dl, tab_bar, tile_id, mr, theme);
            }

            content_area = draw_material_monitors(dl, content_area, tile_id, view, theme);

            if mr.tab == MaterialRackTab::Patchbay {
                if let Some(pb) = &mr.patchbay {
                    draw_material_patchbay(dl, content_area, tile_id, pb, theme);
                }
                return;
            }

            // ── `Panel` Stage Chain Strip (`[NOTES · Chord] → [FOLLOW · Pad] → [ARP · Sparkle · OUT]  [+ Stage]`)
            let strip_h = theme.scale_px(28.0);
            if !mr.stages.is_empty() && content_area.h >= strip_h + theme.scale_px(64.0) {
                let (strip_r, rest) = content_area.split_top(strip_h);
                let (_, rest) = rest.split_top(theme.scale_px(3.0));
                content_area = rest;
                draw_material_stage_strip(dl, strip_r, tile_id, mr, view.focused, theme);
            }

            // ── Inline Typed Side Inputs Strip (only when focused stage reads side streams)
            let side_h = theme.scale_px(22.0);
            if !mr.side_inputs.is_empty() && content_area.h >= side_h + theme.scale_px(64.0) {
                let (side_r, rest) = content_area.split_top(side_h);
                let (_, rest) = rest.split_top(theme.scale_px(3.0));
                content_area = rest;
                draw_material_side_inputs_bar(
                    dl,
                    side_r,
                    tile_id,
                    mr.focused_stage_id,
                    &mr.side_inputs,
                    theme,
                );
            }

            // ── Collapsible `Trace step` Provenance Ribbon
            let trace_h = theme.scale_px(24.0);
            if mr.trace_open
                && !mr.trace_ribbon.is_empty()
                && content_area.h >= trace_h + theme.scale_px(64.0)
            {
                let (trace_r, rest) = content_area.split_top(trace_h);
                let (_, rest) = rest.split_top(theme.scale_px(3.0));
                content_area = rest;
                draw_material_trace_ribbon(
                    dl,
                    trace_r,
                    tile_id,
                    mr.trace_summary.as_deref(),
                    &mr.trace_ribbon,
                    theme,
                );
            }
        } else {
            content_area = draw_material_monitors(dl, content_area, tile_id, view, theme);
        }

        let mut transform_controls_rect: Option<Rect> = None;
        if let Some(stage) = &view.transform_stage {
            if content_area.h >= theme.scale_px(156.0)
                && (stage.is_apply || !stage.controls.is_empty())
            {
                let ctrl_h = theme.scale_px(66.0);
                let (rest, ctrl_area) = content_area.split_bottom(ctrl_h);
                let (rest, _) = rest.split_bottom(4.0);
                content_area = rest;
                transform_controls_rect = Some(ctrl_area);
            }
        }

        // Downstream consumer chips strip when viewing a Values pattern driving Macros/Mods/P-locks/Filter Env.
        if !view.consumers.is_empty() && content_area.h >= 96.0 {
            let (cons_row, rest) = content_area.split_top(24.0);
            content_area = rest;
            dl.text(
                Rect::new(cons_row.x, cons_row.y, 58.0, cons_row.h),
                "DRIVES:",
                theme.font.caption,
                true,
                theme.accent.modulation,
                TextAlign::Left,
            );
            let chips_right = cons_row.right();
            let mut cx = cons_row.x + 60.0;
            let cw = theme.char_width(theme.font.caption);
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
                            theme.font.caption,
                            true,
                            theme.text.muted,
                            TextAlign::Left,
                        );
                    }
                    break;
                }
                let w = (chip.label.chars().count() as f32 * cw + 14.0).min(max_w);
                let r = Rect::new(cx, cons_row.y + 2.0, w, cons_row.h - 4.0);
                dl.panel(
                    r,
                    cbg,
                    cborder,
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.subtle,
                );
                let max_c = ((r.w - 10.0) / cw).max(4.0) as usize;
                dl.text(
                    r.inset(5.0, 0.0),
                    trim_label(&chip.label, max_c),
                    theme.font.caption,
                    true,
                    cfg,
                    TextAlign::Left,
                );
                cx += w + 6.0;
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
    dl.with_lens_geometry(area, theme, |dl, area, theme| {
        dl.panel(
            area,
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.none,
        );
        let inner = area.inset(8.0, 5.0);
        let font = theme.font.caption;
        let micro_font = theme.font.micro;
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
            dl.panel(
                byp_r,
                bg,
                bdr,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.none,
            );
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
                dl.panel(
                    mode_r,
                    bg,
                    bdr,
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.none,
                );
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
                        "Structural transform"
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
                theme.border.hairline,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.none,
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

fn playhead_color(kind: PlaybackUse, theme: &Theme) -> Color {
    match kind {
        PlaybackUse::Placement => theme.accent.playhead,
        PlaybackUse::Override => theme.accent.override_bar,
        PlaybackUse::Audition => theme.accent.audition,
        PlaybackUse::Modulation => theme.accent.modulation,
    }
}

pub(super) fn draw_playheads(
    dl: &mut DisplayList,
    grid: Rect,
    view: &PatternDeckView,
    theme: &Theme,
) {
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

/// Fractional step widths are shared by rendering, picking, and drag distances.
/// Only painted marks have a minimum width.
pub(crate) fn pattern_step_width(bounds: Rect, view: &PatternDeckView) -> f32 {
    bounds.w / view.page_steps.max(1) as f32
}

/// Time positions use the visible page, while grid and label multiples stay
/// anchored to the material's first step as the user pans.
struct StepAxis<'a> {
    view: &'a PatternDeckView,
    bounds: Rect,
    step_w: f32,
    grid_stride: usize,
    label_stride: usize,
    label_w: f32,
    font: f32,
}

impl<'a> StepAxis<'a> {
    fn new(view: &'a PatternDeckView, bounds: Rect, font: f32, theme: &Theme) -> Self {
        let step_w = pattern_step_width(bounds, view);
        let beat = view.steps_per_beat.max(1);
        let bar = view.steps_per_bar.max(1);
        let stride = |min_w: f32| {
            let steps = (min_w / step_w).ceil() as usize;
            if steps <= 1 {
                1
            } else if steps <= beat {
                (steps..=beat)
                    .find(|&n| beat.is_multiple_of(n))
                    .unwrap_or(beat)
            } else {
                // Keep equally spaced whole bars even in an odd meter.
                let bars = steps.div_ceil(bar).min(view.page_steps.max(1));
                bar * bars.next_power_of_two()
            }
        };
        let end = view.page_start + view.page_steps;
        let digits = (end.max(1).ilog10() + 1).max(2);
        let label_w = digits as f32 * theme.char_width(font) + theme.space.xs;
        Self {
            view,
            bounds,
            step_w,
            grid_stride: stride(theme.space.sm),
            label_stride: stride(label_w + theme.space.sm),
            label_w,
            font,
        }
    }

    fn x(&self, step: usize) -> f32 {
        self.bounds.x + (step - self.view.page_start) as f32 * self.step_w
    }

    fn draw_grid(&self, dl: &mut DisplayList, theme: &Theme) {
        let first = self.view.page_start;
        let end = first + self.view.page_steps;
        let bar = self.view.steps_per_bar.max(1);
        let beat = self.view.steps_per_beat.max(1);
        for step in (first.next_multiple_of(self.grid_stride)..end).step_by(self.grid_stride) {
            let color = if step.is_multiple_of(bar.max(self.label_stride)) {
                theme.grid_line(true)
            } else if step.is_multiple_of(beat) {
                theme.border.grid_beat
            } else {
                theme.grid_line(false)
            };
            dl.fill(
                Rect::new(
                    self.x(step),
                    self.bounds.y,
                    theme.stroke.hairline,
                    self.bounds.h,
                ),
                color,
            );
        }
    }

    fn draw_ruler(&self, dl: &mut DisplayList, row: Rect, focus: Color, theme: &Theme) {
        let row = Rect::new(self.bounds.x, row.y, self.bounds.w, row.h);
        if row.is_empty() || self.view.page_steps == 0 {
            return;
        }
        dl.push_hit_rect(row, HitTarget::Pattern(PatternHit::StepRuler));
        let first = self.view.page_start;
        let last = first + self.view.page_steps - 1;
        let cursor = self.view.cursor;
        if (first..=last).contains(&cursor) {
            let w = self.step_w.max(theme.stroke.accent).min(row.w);
            let cell = Rect::new(self.x(cursor).min(row.right() - w), row.y, w, row.h);
            dl.fill(cell, theme.translucent_tint(focus, theme.opacity.strong));
            dl.fill(
                Rect::new(
                    cell.x,
                    cell.bottom() - theme.stroke.accent,
                    w,
                    theme.stroke.accent,
                ),
                focus,
            );
        }
        if self.label_w > row.w {
            return;
        }

        // Keep both ends legible. An off-grid cursor gets its own label only
        // where it fits, and always retains its exact position marker above.
        let label_x = |step| {
            (self.x(step) + (self.step_w - self.label_w) * 0.5)
                .clamp(row.x, (row.right() - self.label_w).max(row.x))
        };
        let separated = |a, b| (label_x(a) - label_x(b)).abs() >= self.label_w + theme.space.xs;
        let show_last = separated(first, last);
        let show_cursor =
            (first..=last).contains(&cursor) && separated(first, cursor) && separated(last, cursor);
        let label = |dl: &mut DisplayList, step: usize| {
            let is_bar = step.is_multiple_of(self.view.steps_per_bar.max(1));
            let is_beat = step.is_multiple_of(self.view.steps_per_beat.max(1));
            let overridden = matches!(&self.view.content, PatternContentView::Notes { steps, .. }
                if steps.get(step - first).is_some_and(|s| s.overridden));
            let color = if step == cursor {
                focus
            } else if overridden {
                override_accent(self.view, theme)
            } else if is_bar {
                theme.text.primary
            } else if is_beat || step == first || step == last {
                theme.text.secondary
            } else {
                theme.text.muted
            };
            dl.text(
                Rect::new(label_x(step), row.y, self.label_w, row.h),
                format!("{:02}", step + 1),
                self.font,
                step == cursor || is_bar || is_beat,
                color,
                TextAlign::Center,
            );
        };
        label(dl, first);
        for step in (first.next_multiple_of(self.label_stride)..last).step_by(self.label_stride) {
            if separated(first, step)
                && separated(last, step)
                && (!show_cursor || separated(cursor, step))
            {
                label(dl, step);
            }
        }
        if show_last {
            label(dl, last);
        }
        if show_cursor {
            label(dl, cursor);
        }
    }
}

/// The note's hit region follows the authored gate, including fractions of
/// a pixel. Only the ink gets a minimum width so a narrow note stays visible.
struct NoteGeometry {
    span: Rect,
    ink: Rect,
}

impl NoteGeometry {
    fn new(sx: f32, ny: f32, width: f32, row_h: f32, theme: &Theme) -> Self {
        let span = Rect::new(sx, ny, width, (row_h - 2.0).max(1.0));
        let ink = if width >= theme.space.sm {
            span.inset(theme.stroke.hairline, 0.0)
        } else {
            Rect {
                w: width.max(theme.stroke.hairline),
                ..span
            }
        };
        Self { span, ink }
    }

    fn draw_body(&self, dl: &mut DisplayList, style: QuadStyle, theme: &Theme) {
        let r = self.ink;
        if r.w <= theme.space.xs || r.h <= style.border_width * 2.0 {
            // Rounded ends and outlines would occupy the entire note.
            let color = if style.border_width >= theme.stroke.accent {
                style.border_color
            } else {
                style.color_top
            };
            dl.fill(r, color);
            return;
        }
        dl.quad_full(r, style);
        if r.w >= theme.scale_px(10.0) && r.h >= theme.scale_px(7.0) {
            draw_glass_top_sheen(dl, r, style.radius, theme.glass.highlight);
        }
        if r.w >= theme.scale_px(14.0) && r.h >= theme.scale_px(7.0) {
            let dot_r = (r.h * 0.18).clamp(1.8, 2.6);
            let dx = r.right() - dot_r - 2.5;
            let dy = r.y + r.h * 0.5;
            dl.rounded(
                Rect::new(dx - dot_r, dy - dot_r, dot_r * 2.0, dot_r * 2.0),
                theme.dimmed(theme.text.primary, theme.opacity.strong),
                dot_r,
            );
        }
    }

    fn emit_hits(&self, dl: &mut DisplayList, step: usize, voice: usize, midi: u8, theme: &Theme) {
        dl.push_hit_rect(
            self.span,
            HitTarget::Pattern(PatternHit::NoteBar { step, voice, midi }),
        );
        let handle = theme.scale_px(6.0);
        let visible = self.span.intersect(dl.current_clip());
        if visible.w >= handle * 3.0 && self.span.right() <= dl.current_clip().right() {
            dl.push_hit_rect(
                Rect::new(self.span.right() - handle, self.span.y, handle, self.span.h),
                HitTarget::Pattern(PatternHit::NoteResizeRight { step, voice, midi }),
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
        theme.stroke.hairline,
        theme.glow.none,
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
    dl.panel(
        pill_r,
        pbg,
        pborder,
        theme.radii.badge,
        theme.stroke.hairline,
        theme.glow.none,
    );
    dl.text(
        pill_r,
        spec.pill_label,
        theme.font.micro,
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
        theme.scale_px(22.0)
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
            theme.stroke.hairline,
            theme.glow.none,
        );

        let py = bar_rect.y + 2.0;
        let ph = (bar_rect.h - 4.0).max(12.0);
        let pfont = theme.font.micro;
        let pcw = theme.char_width(pfont).max(1.0);
        let mut rx = bar_rect.right() - 4.0;

        // Rightmost pill: `[Bloom]` toggle (when editable) or semantic state badge (`BYPASSED`/`DERIVED`).
        if step_editable && !has_zones {
            let bloom_lbl = if view.phrase_bloom_active {
                "● Bloom"
            } else {
                "Bloom"
            };
            let bw = (bloom_lbl.chars().count() as f32 * pcw + theme.scale_px(14.0))
                .max(theme.scale_px(54.0));
            rx -= bw;
            let br = Rect::new(rx, py, bw, ph);
            let (bg, bdr, fg) = if view.phrase_bloom_active {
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
                theme.stroke.hairline,
                if view.phrase_bloom_active {
                    theme.glow.active
                } else {
                    theme.glow.none
                },
            );
            dl.text(
                br,
                bloom_lbl,
                pfont,
                view.phrase_bloom_active,
                fg,
                TextAlign::Center,
            );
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
            dl.panel(
                tr,
                bg,
                bdr,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.none,
            );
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
            dl.panel(
                gr,
                gbg,
                gborder,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.none,
            );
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
    let axis = StepAxis::new(view, grid, theme.font.caption, theme);
    let step_w = axis.step_w;

    dl.fill(step_hdr, theme.surface.recessed);
    let hdr_clip = Rect::new(
        step_hdr.x,
        step_hdr.y,
        (gutter_w - 2.0).max(1.0),
        step_hdr.h,
    );
    dl.with_clip(hdr_clip, |dl| {
        if has_zones {
            let hdr_font = theme.font.caption;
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
            let hdr_font = theme.font.micro;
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
    let active_cur_col = if view.phrase_bloom_active {
        theme.accent.edit
    } else {
        theme.accent.focus
    };
    axis.draw_ruler(dl, step_hdr, active_cur_col, theme);

    // Optional compact sparse event / Variation delta badge strip (`×N`, `?P%`, `rK`, `Δ`).
    if badge_strip_h >= 12.0 {
        dl.fill(
            badge_strip,
            theme.dimmed(theme.surface.recessed, theme.opacity.strong),
        );
        dl.fill(
            Rect::new(
                badge_strip.x,
                badge_strip.bottom() - 1.0,
                badge_strip.w,
                1.0,
            ),
            theme.dimmed(theme.border.subtle, theme.opacity.prominent),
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
        let bfont = theme.font.micro;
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
                    if step_w < bcw + theme.space.sm {
                        dl.fill(
                            Rect::new(
                                sx,
                                badge_strip.y + theme.space.xs,
                                step_w.max(theme.stroke.hairline),
                                badge_strip.h - theme.space.sm,
                            ),
                            col,
                        );
                        continue;
                    }
                    let pr = Rect::new(
                        sx + 1.0,
                        badge_strip.y + 1.5,
                        step_w - 2.0,
                        (badge_strip.h - 3.5).max(10.0),
                    );
                    let (pbg, pborder, pfg) = theme.pill_colors(col, false);
                    dl.panel(
                        pr,
                        pbg,
                        pborder,
                        theme.radii.badge,
                        0.8,
                        if st.selected {
                            theme.glow.active
                        } else {
                            theme.glow.none
                        },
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
                theme.dimmed(theme.grid_line(false), theme.opacity.secondary),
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
                        let font_sz = theme.font.caption.min(row_h * 0.85).max(theme.font.nano);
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
                        theme.font.caption.min(row_h * 0.85).max(theme.font.nano),
                        false,
                        theme.text.muted,
                        TextAlign::Right,
                    );
                }
            } else if row_h >= 12.0 || pc == view.root_pc || pc == 0 {
                dl.text(
                    Rect::new(roll_body.x + 2.0, y, gutter_w - 6.0, row_h.max(13.0)),
                    midi_note_str_in_key(midi, view.prefers_flats),
                    theme.font.caption.min(row_h * 0.85).max(theme.font.nano),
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
                Rect::new(sx, grid.y, step_w.max(theme.stroke.hairline), grid.h),
                theme.translucent_tint(override_accent(view, theme), 0.25),
            );
        }
        if st.selected {
            dl.fill(
                Rect::new(sx, grid.y, step_w.max(theme.stroke.accent), grid.h),
                theme.translucent_tint(active_cur_col, 0.28),
            );
        }
    }
    axis.draw_grid(dl, theme);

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
                if bx1 > bx0 && by1 > by0 + 1.0 {
                    let box_r =
                        Rect::new(bx0, by0, (bx1 - bx0).max(theme.stroke.accent), by1 - by0);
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
            // As onsets converge, long ghost chords must stay behind short
            // foreground notes, even when each note is a single pixel.
            let detail = (step_w / theme.space.sm).clamp(theme.opacity.ghost, 1.0);
            let ghost_fill =
                theme.translucent_tint(theme.badges.pointer, theme.opacity.ghost * detail);
            let ghost_border = theme.dimmed(theme.badges.pointer, theme.opacity.muted * detail);
            for gs in ghost_notes {
                if gs.midi < lo || gs.midi > hi {
                    continue;
                }
                let gx = grid.x + (gs.step_rel as f32 + gs.offset) * step_w;
                if gx >= grid.right() {
                    continue;
                }
                let gw = (step_w * gs.gate).max(theme.stroke.hairline);
                let gy = pitch_layout.y_for_midi(gs.midi) + 2.0;
                if gy + row_h < grid.y || gy > grid.bottom() {
                    continue;
                }
                let gh = (row_h - 4.0).max(3.5);
                if gw < theme.space.sm {
                    dl.fill(Rect::new(gx, gy, gw, gh), ghost_border);
                    continue;
                }
                let grect = Rect::new(gx, gy, gw, gh).inset(theme.stroke.hairline, 0.0);
                dl.quad(
                    grect,
                    QuadStyle::solid(ghost_fill).with_radius((gh * 0.45).min(theme.radii.note)),
                );
                draw_dashed_rect_outline(dl, grect, 1.0, ghost_border, 4.0, 3.0);
            }
        }

        // 2. Smooth cubic-Bézier voice-leading splines & vertical chord pillars on melodic rolls.
        if !has_zones && step_w >= theme.space.sm {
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
                        QuadStyle::solid(theme.dimmed(pillar_col, theme.opacity.secondary))
                            .with_radius(1.2),
                    );
                }
                let lead_y = pitch_layout.y_for_midi(top_midi) + row_h * 0.5;
                let gate_w = (step_w * st.gate.max(0.25) - 2.0).max(5.0);
                active_heads.push((sx + 1.0, gate_w, lead_y));
            }
            let spline_col = theme.dimmed(accent, theme.opacity.ghost);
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
                dl.polyline(&pts, 1.2, spline_col, theme.glow.none, None);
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
                    let geometry = NoteGeometry::new(sx, ny, step_w * ev.gate, row_h, theme);
                    let nr = geometry.ink;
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
                        fill_top = theme.dimmed(fill_top, theme.opacity.prominent);
                        fill_bot = theme.dimmed(fill_bot, theme.opacity.prominent);
                    }
                    let multi_sel = view
                        .selected_notes
                        .binary_search(&(ev.step_index, ev.midi))
                        .is_ok();
                    let (border_col, border_w, glow) =
                        if ev.focused_voice && view.phrase_bloom_active {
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
                            (
                                theme.dimmed(theme.accent.warning_key, theme.opacity.secondary),
                                1.0,
                                0.0,
                            )
                        } else if hit {
                            (hit_border_col, 1.0, theme.glow.active_note)
                        } else {
                            (base_col, 0.8, 0.0)
                        };
                    if hit && theme.glow.active_note > 0.0 {
                        dl.quad_full(
                            nr.expand(3.0),
                            QuadStyle::radial_glow(
                                theme.dimmed(base_col, theme.opacity.ghost),
                                nr.h * 0.75,
                                theme.glow.active_note * 0.55,
                            ),
                        );
                    }
                    let note_r = (nr.h * 0.46).min(6.0);
                    if ev.gate < 0.96 && ev.offset < 0.001 && step_w >= 10.0 {
                        let slot_r = Rect::new(sx + 1.0, ny, (step_w - 2.0).max(nr.w), nr.h);
                        dl.rounded(slot_r, theme.translucent_tint(base_col, 0.14), note_r);
                    }
                    geometry.draw_body(
                        dl,
                        QuadStyle::gradient(fill_top, fill_bot)
                            .with_radius(note_r)
                            .with_border(border_col, border_w)
                            .with_emissive(if hit {
                                theme.glow.active_note.max(glow)
                            } else {
                                glow
                            }),
                        theme,
                    );
                    if ev.primary && !occluded[ev_idx] && nr.w >= 24.0 && nr.h >= 12.0 {
                        dl.text(
                            nr.inset(3.0, 0.0),
                            &ev.note_name,
                            theme.font.micro,
                            true,
                            label_col,
                            TextAlign::Left,
                        );
                    }
                    if ev.focused_voice {
                        compose_anchor_pt = Some(compose_note_anchor(nr, grid, step_w));
                    }
                    geometry.emit_hits(dl, ev.step_index, ev.voice, ev.midi, theme);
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
                        let geometry = NoteGeometry::new(sx, ny, step_w * v.gate, row_h, theme);
                        let nr = geometry.ink;
                        let sibling_on_cursor = st.selected && multi_voice && !v.selected;
                        let hit = is_step_sounding(&view.playheads, st.step_index, v.gate);
                        let (mut fill_top, mut fill_bot, hit_border_col, label_col) =
                            theme.note_bar_colors(base_col, v.velocity, hit, sibling_on_cursor);
                        if st.inherited && !st.selected && !hit {
                            fill_top = theme.dimmed(fill_top, theme.opacity.prominent);
                            fill_bot = theme.dimmed(fill_bot, theme.opacity.prominent);
                        }
                        let multi_sel = view
                            .selected_notes
                            .binary_search(&(st.step_index, v.midi))
                            .is_ok();
                        let (border_col, border_w, glow) = if v.selected && view.phrase_bloom_active
                        {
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
                            (theme.dimmed(base_col, theme.opacity.prominent), 1.0, 0.0)
                        } else if hit {
                            (hit_border_col, 1.0, theme.glow.active_note)
                        } else {
                            (base_col, 0.8, 0.0)
                        };
                        if hit && theme.glow.active_note > 0.0 {
                            dl.quad_full(
                                nr.expand(3.0),
                                QuadStyle::radial_glow(
                                    theme.dimmed(base_col, theme.opacity.ghost),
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
                        geometry.draw_body(
                            dl,
                            QuadStyle::gradient(fill_top, fill_bot)
                                .with_radius(note_r)
                                .with_border(border_col, border_w)
                                .with_emissive(if hit {
                                    theme.glow.active_note.max(glow)
                                } else {
                                    glow
                                }),
                            theme,
                        );
                        if nr.w >= 24.0 && nr.h >= 11.0 {
                            let lbl = if v.is_root && st.conditional {
                                format!("{} {}", v.note_name, st.condition_label)
                            } else {
                                v.note_name.clone()
                            };
                            dl.text(
                                nr.inset(3.0, 0.0),
                                lbl,
                                theme.font.micro,
                                v.selected || v.is_root,
                                label_col,
                                TextAlign::Left,
                            );
                        }
                        if v.selected {
                            compose_anchor_pt = Some(compose_note_anchor(nr, grid, step_w));
                        }
                        geometry.emit_hits(dl, st.step_index, voice_idx, v.midi, theme);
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
            theme.font.caption,
            true,
            theme.text.muted,
            TextAlign::Right,
        );
        dl.with_clip(vgrid, |dl| {
            for frac in [0.25_f32, 0.50, 0.75] {
                let ref_col = if (frac - 0.50).abs() < 0.01 {
                    theme.dimmed(theme.grid_line(false), theme.opacity.prominent)
                } else {
                    theme.dimmed(theme.grid_line(false), theme.opacity.muted)
                };
                dl.fill(
                    Rect::new(vgrid.x, vgrid.y + vgrid.h * frac, vgrid.w, 1.0),
                    ref_col,
                );
            }
            StepAxis {
                bounds: vgrid,
                ..axis
            }
            .draw_grid(dl, theme);
            let draw_velocity = |dl: &mut DisplayList,
                                 cell: Rect,
                                 vel: f32,
                                 col: Color,
                                 focused: bool,
                                 glow: f32| {
                let cx = cell.center()[0];
                let head_r = if focused {
                    theme.scale_px(4.8)
                } else {
                    theme.scale_px(3.8)
                };
                if cell.w < head_r * 2.0 + theme.stroke.hairline {
                    let h = (vgrid.h * vel.clamp(0.05, 1.0)).max(theme.stroke.hairline);
                    let w = (cell.w - theme.stroke.hairline).max(theme.stroke.hairline);
                    let bar = Rect::new(cx - w * 0.5, vgrid.bottom() - h, w, h);
                    dl.fill(
                        bar,
                        if focused {
                            col
                        } else {
                            theme.dimmed(col, theme.opacity.prominent)
                        },
                    );
                    dl.fill(Rect::new(bar.x, bar.y, w, theme.stroke.accent), col);
                    return;
                }
                let usable_h = (vgrid.h - head_r - 4.0).max(4.0);
                let stem_h = usable_h * vel.clamp(0.05, 1.0);
                let head_y = vgrid.bottom() - 2.0 - stem_h;
                dl.rounded(
                    Rect::new(cx - 1.0, head_y, 2.0, stem_h),
                    if focused {
                        col
                    } else {
                        theme.dimmed(col, theme.opacity.prominent)
                    },
                    1.0,
                );
                let glow_r = head_r * 2.0;
                dl.quad(
                    Rect::new(cx - glow_r, head_y - glow_r, glow_r * 2.0, glow_r * 2.0),
                    QuadStyle::radial_glow(
                        theme.dimmed(
                            col,
                            if focused {
                                theme.opacity.ghost
                            } else {
                                theme.opacity.trace
                            },
                        ),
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
                            theme.stroke.hairline,
                        )
                        .with_emissive(glow),
                );
            };

            if !sub_notes.is_empty() {
                // Group simultaneous voices at the same (step_rel, offset) so chord stacks
                // share one non-zero stem owned through the next distinct onset in the step.
                for (ev, end) in subdivided_velocity_stems(sub_notes) {
                    let sx = vgrid.x + (ev.step_rel as f32 + ev.offset) * step_w;
                    let span = ((end - ev.offset) * step_w).max(theme.stroke.hairline * 2.0);
                    let width = span.min((step_w * 0.4).max(theme.space.md));
                    let cell = Rect::new(sx, vgrid.y, width, vgrid.h);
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
                        (
                            theme.dimmed(theme.accent.warning_key, theme.opacity.prominent),
                            0.14,
                        )
                    } else if ev.offset > 0.001 {
                        (theme.substep_note_accent(accent), 0.10)
                    } else {
                        (accent, 0.10)
                    };
                    draw_velocity(dl, cell, ev.velocity, col, ev.focused_voice, glow);
                    dl.push_hit_rect(
                        cell,
                        HitTarget::Pattern(PatternHit::VelocityStem {
                            step: ev.step_index,
                            voice: ev.voice,
                        }),
                    );
                }
            } else {
                for (i, st) in steps.iter().enumerate() {
                    if !st.active {
                        continue;
                    }
                    let sx = vgrid.x + i as f32 * step_w;
                    let cell = Rect::new(sx, vgrid.y, step_w, vgrid.h);
                    let Some((voice_idx, voice)) = st.velocity_stem() else {
                        continue;
                    };
                    let hit = is_step_sounding(&view.playheads, st.step_index, voice.gate);
                    let col = if voice.selected {
                        active_cur_col
                    } else if hit {
                        theme.lit_accent(accent, 0.24)
                    } else {
                        accent
                    };
                    let glow = if hit {
                        theme.glow.active_note * 0.85
                    } else if voice.selected {
                        0.32
                    } else {
                        0.10
                    };
                    draw_velocity(dl, cell, voice.velocity, col, voice.selected, glow);
                    dl.push_hit_rect(
                        cell,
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

/// Collapse simultaneous voices at the same `(step_rel, offset)` into one velocity stem
/// per onset, preferring the focused chord tone, then selected, then primary, and pairing
/// each onset with the start of the next distinct onset in the same step (or `1.0`).
fn subdivided_velocity_stems(
    sub_notes: &[cadence_app::view::SubStepNoteView],
) -> Vec<(&cadence_app::view::SubStepNoteView, f32)> {
    const OFFSET_EPS: f32 = 1e-4;
    let mut ordered: Vec<&cadence_app::view::SubStepNoteView> = sub_notes.iter().collect();
    ordered.sort_by(|a, b| {
        a.step_rel
            .cmp(&b.step_rel)
            .then_with(|| a.offset.total_cmp(&b.offset))
            .then_with(|| a.voice.cmp(&b.voice))
    });

    let rank = |ev: &cadence_app::view::SubStepNoteView| {
        (
            ev.focused_voice,
            ev.selected,
            ev.primary,
            std::cmp::Reverse(ev.voice),
        )
    };

    let mut groups: Vec<&cadence_app::view::SubStepNoteView> = Vec::new();
    for ev in ordered {
        if let Some(last) = groups.last_mut() {
            if last.step_rel == ev.step_rel && (ev.offset - last.offset).abs() <= OFFSET_EPS {
                if rank(ev) > rank(last) {
                    *last = ev;
                }
                continue;
            }
        }
        groups.push(ev);
    }

    let mut out = Vec::with_capacity(groups.len());
    for (idx, &ev) in groups.iter().enumerate() {
        let end = groups
            .get(idx + 1)
            .filter(|next| next.step_rel == ev.step_rel)
            .map_or(1.0, |next| next.offset);
        out.push((ev, end.max(ev.offset + OFFSET_EPS)));
    }
    out
}

struct PhraseComposeHaloGeometry {
    rcx: f32,
    rcy: f32,
    ring_rx: f32,
    ring_ry: f32,
    dur_rect: Rect,
    petal_rects: Vec<Rect>,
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
    let safe_roll = pitch_grid.inset(theme.space.xs, theme.space.xs);
    let ph = (theme.line_height(theme.font.caption)
        + theme.line_height(theme.font.nano)
        + theme.space.xs)
        .min((safe_roll.h * 0.22).max(theme.space.pill_h));
    let top_fz = theme.font.caption;
    let sub_fz = theme.font.nano;
    let top_cw = theme.char_width(top_fz);
    let sub_cw = theme.char_width(sub_fz);

    let ring_ry = theme
        .scale_px(86.)
        .min((safe_roll.h - ph - theme.space.sm).max(0.0) * 0.48)
        .max(theme.space.pill_h);
    let ring_rx = (ring_ry * 1.75 + theme.scale_px(28.))
        .min((safe_roll.w * 0.30).max(theme.scale_px(88.)))
        .max(ring_ry + theme.space.lg);

    let pad_x = (ring_rx + theme.scale_px(78.)).min(safe_roll.w * 0.48);
    let pad_y = (ring_ry + ph * 0.55 + theme.space.xs).min(safe_roll.h * 0.48);
    let rcx = note_head[0].clamp(
        (safe_roll.x + pad_x).min(safe_roll.center()[0]),
        (safe_roll.right() - pad_x).max(safe_roll.center()[0]),
    );
    let rcy = note_head[1].clamp(
        (safe_roll.y + pad_y).min(safe_roll.center()[1]),
        (safe_roll.bottom() - pad_y).max(safe_roll.center()[1]),
    );

    let dur_txt = &comp.dur_label;
    let dur_font = theme.font.micro;
    let dur_w = (dur_txt.chars().count() as f32 * theme.char_width(dur_font) + theme.space.md)
        .max(theme.scale_px(34.0));
    let dur_h = theme.space.pill_h.min(ph);
    let dur_rect = Rect::new(rcx - dur_w * 0.5, rcy - dur_h * 0.5, dur_w, dur_h);

    let mut rects: Vec<Rect> = Vec::with_capacity(comp.petals.len());
    let max_pw = (safe_roll.w * 0.25).clamp(theme.scale_px(64.), theme.scale_px(124.));

    for petal in &comp.petals {
        let w_top = petal.preview_label.chars().count() as f32 * top_cw;
        let w_sub = petal.label.chars().count() as f32 * sub_cw;
        let pw = (w_top.max(w_sub) + theme.space.lg).clamp(theme.scale_px(60.0), max_pw);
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
    }

    let head_clear = Rect::new(
        note_head[0] - theme.scale_px(14.),
        note_head[1] - theme.space.sm,
        theme.scale_px(28.),
        theme.space.sm * 2.,
    );
    let center_clear = dur_rect.expand(theme.space.xs);
    let gap = theme.scale_px(3.);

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
                        rects[i].x = (rects[i].x + sign * (inter.w + gap))
                            .clamp(safe_roll.x, (safe_roll.right() - pw).max(safe_roll.x));
                    } else {
                        let sign = if rects[i].center()[1] < avoid.center()[1] {
                            -1.0
                        } else {
                            1.0
                        };
                        rects[i].y = (rects[i].y + sign * (inter.h + gap))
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
        if (rcx - note_head[0]).hypot(rcy - note_head[1]) > 6.0 {
            draw_dashed_segment(
                dl,
                note_head,
                [rcx, rcy],
                1.2,
                theme.dimmed(theme.accent.edit, theme.opacity.subdued),
                4.0,
                3.5,
                0.0,
            );
        }

        let dash_count = 36usize;
        let dash_step = TAU / dash_count as f32;
        let dash_arc = dash_step * 0.45;
        let (orbit_col, _) = theme.radial_orbit_ring(true);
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
                theme.glow.none,
                None,
            );
        }

        // Center duration badge pill (`1/16`, `1/12T`, `3/16.`).
        let dur_txt = &comp.dur_label;
        let dur_font = theme.font.micro;
        let dur_rect = geom.dur_rect;
        let (dbg, dborder, dfg) = theme.pill_colors(theme.accent.edit, true);
        dl.panel(
            dur_rect,
            dbg,
            dborder,
            dur_rect.h * 0.5,
            theme.stroke.hairline,
            theme.glow.subtle,
        );
        dl.text(
            dur_rect,
            dur_txt.as_str(),
            dur_font,
            true,
            dfg,
            TextAlign::Center,
        );

        let top_fz = theme.font.caption;
        let sub_fz = theme.font.nano;
        let rects = &geom.petal_rects;
        let ph = rects.first().map_or(theme.space.row_h, |r| r.h);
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
                    theme.dimmed(colors[idx], theme.opacity.faint),
                    theme.glow.none,
                    None,
                );
            }
        }

        let top_h = ph * 0.52;
        for (idx, (petal, pr)) in comp.petals.iter().zip(rects.iter()).enumerate() {
            let pcol = colors[idx];
            let (top, bottom, border, text) = theme.radial_petal_surface(pcol, false, false);
            dl.quad_full(
                *pr,
                QuadStyle::gradient(top, bottom)
                    .with_radius(theme.space.sm)
                    .with_border(border, theme.stroke.hairline),
            );
            let rail = Rect::new(
                pr.x + theme.space.xs,
                pr.y + theme.space.xs,
                3.,
                (pr.h - theme.space.sm).max(1.),
            );
            dl.rounded(rail, theme.radial_petal_rail(pcol, false, false), 1.5);
            let body = pr
                .split_left(theme.space.sm + 2.)
                .1
                .split_right(theme.space.xs)
                .0;
            let (headline, detail) = body.split_top(top_h);
            // Chord names repeat across octaves. Preserve the action and its
            // direction when the compact layout cannot fit a second line.
            let one_line = ph < theme.line_height(top_fz) + theme.line_height(sub_fz)
                || petal.label == petal.preview_label;
            let top_txt = if one_line {
                petal.label
            } else {
                &petal.preview_label
            };
            let label = if one_line { body } else { headline };
            dl.text(
                label,
                trim_label(top_txt, theme.fit_chars(label.w, top_fz)),
                top_fz,
                true,
                text,
                TextAlign::Center,
            );
            if !one_line {
                dl.text(
                    detail,
                    trim_label(petal.label, theme.fit_chars(detail.w, sub_fz)),
                    sub_fz,
                    false,
                    theme.muted_accent(pcol),
                    TextAlign::Center,
                );
            }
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
    let fz = theme.font.caption;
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
                .with_border(theme.accent.edit, theme.stroke.focus)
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
            dl.panel(
                tag_r,
                tbg,
                tborder,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.none,
            );
            dl.text(
                tag_r,
                key_lbl,
                theme.font.micro,
                true,
                tfg,
                TextAlign::Center,
            );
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
        let w = step_w * ev.gate;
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
        let readout = format!(
            "STEP {:02}/{:02}  ·  {state_lbl}",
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

    let grid = pads_area.inset(theme.space.xs, 0.0);
    if grid.is_empty() {
        return;
    }
    let ruler_h = theme.line_height(theme.font.caption);
    let pad_h = (grid.h * 0.52)
        .clamp(theme.scale_px(28.0), theme.scale_px(72.0))
        .min((grid.h - ruler_h - theme.space.xs).max(0.0));
    let pad_y = grid.y + (grid.h - pad_h - ruler_h - theme.space.xs) * 0.5;
    let pads = Rect::new(grid.x, pad_y, grid.w, pad_h);
    let axis = StepAxis::new(view, pads, theme.font.caption, theme);
    let ruler = Rect::new(grid.x, pads.bottom() + theme.space.xs, grid.w, ruler_h);
    axis.draw_ruler(dl, ruler, theme.accent.focus, theme);
    if pads.is_empty() {
        return;
    }
    let step_w = axis.step_w;
    let compact = step_w < theme.space.md;
    let rows = pads.expand(theme.space.xs);
    let guides = Rect::new(pads.x, rows.y, pads.w, rows.h);
    dl.fill(pads, theme.surface.recessed);
    StepAxis {
        bounds: guides,
        ..axis
    }
    .draw_grid(dl, theme);
    for (i, st) in steps.iter().enumerate() {
        let sx = grid.x + i as f32 * step_w;
        let is_beat = st.step_index.is_multiple_of(view.steps_per_beat.max(1));
        let cell = Rect::new(sx, pad_y, step_w, pad_h);
        dl.push_hit_rect(
            cell,
            HitTarget::Pattern(PatternHit::RhythmPad {
                step: st.step_index,
            }),
        );
        let hit = is_step_sounding(&view.playheads, st.step_index, 1.0);
        let in_span = view
            .selected_step_range
            .is_some_and(|(s0, s1)| st.step_index >= s0 && st.step_index <= s1);
        let pad_sel = st.selected || in_span;
        let sel_col = theme.focus_ring(theme.accent.focus);
        if compact {
            // Rest cells leave the grid visible. A hit occupies only its own
            // column, with a one-pixel ink minimum even at subpixel widths.
            let w = (step_w - theme.stroke.hairline).max(theme.stroke.hairline);
            let mark = Rect::new(
                (sx + (step_w - w) * 0.5).clamp(pads.x, (pads.right() - w).max(pads.x)),
                pad_y,
                w,
                pad_h,
            );
            if st.active {
                dl.fill(
                    mark,
                    if hit || pad_sel {
                        theme.lit_accent(accent, 0.26)
                    } else {
                        accent
                    },
                );
            }
            if pad_sel {
                dl.fill(
                    Rect::new(mark.x, mark.y - theme.space.xs, mark.w, theme.space.xs),
                    sel_col,
                );
                dl.fill(
                    Rect::new(mark.x, mark.bottom(), mark.w, theme.space.xs),
                    sel_col,
                );
            }
            continue;
        }
        let gap = theme.space.xs * 0.5;
        let left = if is_beat && i > 0 {
            theme.space.xs
        } else {
            gap
        };
        let r = Rect::new(sx + left, pad_y, step_w - left - gap, pad_h);
        let (fill_top, fill_bot, border, glow) = if st.active {
            let base = if hit {
                theme.lit_accent(accent, 0.26)
            } else {
                theme.dimmed(accent, theme.opacity.strong)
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
                    theme.dimmed(accent, theme.opacity.muted),
                    theme.radii.pill + 4.0,
                    theme.glow.active_note * 0.65,
                ),
            );
        }
        dl.quad_full(
            r,
            QuadStyle::gradient(fill_top, fill_bot)
                .with_radius(theme.radii.pill)
                .with_border(
                    border,
                    if pad_sel {
                        theme.stroke.accent
                    } else {
                        theme.stroke.hairline
                    },
                )
                .with_emissive(glow),
        );
        if st.active {
            draw_glass_top_sheen(dl, r, 4.0, theme.glass.highlight);
        }
    }
    draw_playheads(dl, guides, view, theme);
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
                    "{unit_lbl} · {mode_label} · step {} = {val_lbl} ({point_state})",
                    view.cursor + 1
                ),
                "VALUES",
                68.0,
                accent,
            )
        } else if !view.sources.is_empty() {
            (
                format!(
                    "{unit_lbl} · {mode_label} · step {} = {val_lbl}",
                    view.cursor + 1
                ),
                "DERIVED",
                72.0,
                theme.accent.focus,
            )
        } else {
            (
                format!(
                    "{unit_lbl} · {mode_label} · step {} = {val_lbl}",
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
        let axis_font = theme.font.micro;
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

    let time_bounds = Rect::new(inner_x0, plot.y, inner_w, plot.h);
    let axis = StepAxis::new(view, time_bounds, theme.font.micro, theme);
    if ruler_h > 0.0 {
        let ruler = Rect::new(plot.x, plot_frame.y, plot.w, ruler_h);
        axis.draw_ruler(dl, ruler, theme.accent.focus, theme);
    }

    dl.quad_full(
        plot,
        QuadStyle::gradient(theme.surface.recessed, theme.surface.canvas)
            .with_radius(theme.radii.pill)
            .with_border(theme.border.subtle, theme.stroke.hairline),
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
            theme.dimmed(theme.grid_line(false), theme.opacity.muted),
        );

        axis.draw_grid(dl, theme);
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
                if sx1 > sx0 {
                    dl.panel(
                        Rect::new(
                            sx0,
                            plot.y + 2.0,
                            (sx1 - sx0).max(theme.stroke.accent),
                            (plot.h - 4.0).max(2.0),
                        ),
                        theme.translucent_tint(theme.accent.focus, 0.14),
                        theme.subtle_border(theme.accent.focus),
                        2.0,
                        theme.stroke.hairline,
                        theme.glow.subtle,
                    );
                }
            }
        }

        // Cursor column marker.
        if view.cursor >= view.page_start && view.cursor < view.page_start + view.page_steps {
            let cx = map_x((view.cursor - view.page_start) as f64);
            dl.rounded_glow(
                Rect::new(cx, plot.y, 1.5, plot.h),
                theme.dimmed(theme.accent.focus, theme.opacity.secondary),
                0.0,
                theme.glow.none,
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
                (
                    3.0,
                    theme.dimmed(accent, theme.opacity.prominent),
                    theme.border.subtle,
                    0.12,
                )
            };
            if is_cur || is_lit {
                dl.quad_full(
                    Rect::new(px - rad * 2.0, py - rad * 2.0, rad * 4.0, rad * 4.0),
                    QuadStyle::radial_glow(
                        theme.dimmed(fill, theme.opacity.muted),
                        rad * 2.0,
                        glow * 0.65,
                    ),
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

        draw_playheads(dl, time_bounds, view, theme);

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
                            theme.dimmed(pcol, theme.opacity.muted),
                            8.0,
                            theme.glow.playhead * 0.75,
                        ),
                    );
                    dl.panel(
                        Rect::new(px - 3.0, py - 3.0, 6.0, 6.0),
                        theme.lit_accent(pcol, 0.30),
                        theme.text.primary,
                        3.0,
                        theme.stroke.hairline,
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
    let idx = curve.partition_point(|&(x, _)| x <= rel);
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
            phrase_bloom_active: false,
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
            selected_step_range: None,
            selected_pitch_range: None,
            selected_notes: Vec::new(),
            pitch_viewport_locked: false,
            material_rack: None,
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
        literal_edit.phrase_bloom_active = true;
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
        derived.material_rack = Some(Box::new(cadence_app::view::MaterialRackView {
            occurrence: None,
            destination: None,
            tab: cadence_app::MaterialRackTab::Panel,
            output_node_id: 1,
            output_name: "Transpose".into(),
            focused_stage_id: 1,
            focused_authored_id: 1,
            stages: vec![
                cadence_app::view::MaterialStageChipView {
                    authored_id: 2,
                    id: 2,
                    name: "Lead".into(),
                    kind_tag: "XPOSE",
                    detail: "BYP".into(),
                    stream_kind: cadence_app::view::MaterialStreamKind::Notes,
                    bypassed: true,
                    can_bypass: true,
                    pointer_count: 1,
                    active: false,
                    is_output: false,
                    is_side_source: false,
                    pinned_monitor: false,
                    override_badge: None,
                    mini_activity: vec![0.5; 8],
                },
                cadence_app::view::MaterialStageChipView {
                    authored_id: 1,
                    id: 1,
                    name: "Transpose".into(),
                    kind_tag: "XPOSE",
                    detail: "+12st".into(),
                    stream_kind: cadence_app::view::MaterialStreamKind::Notes,
                    bypassed: false,
                    can_bypass: true,
                    pointer_count: 1,
                    active: true,
                    is_output: true,
                    is_side_source: false,
                    pinned_monitor: true,
                    override_badge: None,
                    mini_activity: vec![0.6; 8],
                },
            ],
            side_inputs: Vec::new(),
            edit_scope: cadence_app::MaterialEditScope::SharedSource,
            available_section: None,
            available_visit: None,
            available_placement: None,
            has_active_scope_override: false,
            uses_count: 1,
            trace_open: false,
            trace_summary: None,
            trace_ribbon: Vec::new(),
            pin_output_monitor: true,
            monitors: Vec::new(),
            patchbay: None,
        }));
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
        assert!(dl_r.base.texts.iter().any(|t| t.text == "RHYTHM"));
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
        assert!(dl_e.base.texts.iter().any(|t| t.text.contains("EUCLIDEAN")));
        assert!(!dl_e
            .base
            .texts
            .iter()
            .any(|t| t.text.contains("toggle hit")));
    }

    #[test]
    fn values_sub_header_distinguishes_authored_derived_and_seeded_steps() {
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
            .any(|t| t.text.contains("(authored)") && !t.text.contains("Drag breakpoint")));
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
            .any(|t| t.text.contains("step ") && t.text.contains(" = ")));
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
            .any(|t| t.text.contains("step ") && t.text.contains(" = ")));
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
                voice: 0,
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
                        let other_w = step_w * other.gate;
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
        pat.phrase_bloom_active = true;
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

        // Verify all `Phrase Bloom` petals and center duration badge separate without overlap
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
        for scale in [0.85, 1.0, 1.5] {
            let ui = crate::metrics::UiMetrics::for_family(
                compact_roll,
                scale,
                crate::metrics::FontFamily::default(),
            );
            let theme = theme.with_font_tokens(ui.font);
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

    #[test]
    fn piano_roll_row_height_is_monotonically_non_decreasing_across_zoom() {
        let grid = Rect::new(0.0, 0.0, 800.0, 1200.0);
        for rows in 8..=20u8 {
            let mut prev = 0.0_f32;
            for step in 5..=20 {
                let vz = step as f32 * 0.1;
                let layout = PianoRollPitchLayout::new((48, 48 + rows - 1), grid, vz, Some(54), 0);
                assert!(
                    layout.row_h >= prev - 1e-4,
                    "rows={rows} vz={vz:.1}: row_h {} regressed below {prev}",
                    layout.row_h
                );
                prev = layout.row_h;
            }
        }
    }

    #[test]
    fn subdivided_velocity_stems_group_equal_offsets_and_prefer_focused_chord_tone() {
        use cadence_app::view::SubStepNoteView;
        let mk = |step_rel, offset, voice, midi, velocity, primary, focused| SubStepNoteView {
            step_index: step_rel,
            step_rel,
            voice,
            offset,
            midi,
            note_name: cadence_core::music::note_name(midi),
            velocity,
            gate: 0.5,
            primary,
            selected: focused,
            focused_voice: focused,
        };
        let sub_notes = vec![
            mk(0, 0.0, 0, 60, 0.70, true, false),
            mk(0, 0.0, 1, 64, 0.92, false, true), // focused chord tone at identical offset!
            mk(0, 0.5, 0, 67, 0.60, true, false),
        ];
        let stems = subdivided_velocity_stems(&sub_notes);
        assert_eq!(stems.len(), 2, "two distinct onsets must produce two stems");
        assert_eq!(
            stems[0].0.voice, 1,
            "stem at offset 0.0 must select the focused chord tone"
        );
        assert!(
            (stems[0].1 - 0.5).abs() < 1e-4,
            "first onset must span to next distinct onset 0.5, got {}",
            stems[0].1
        );
        assert!(
            stems[0].1 > stems[0].0.offset,
            "equal-offset chord must still yield positive stem span"
        );
        assert_eq!(stems[1].0.voice, 0);
        assert!((stems[1].1 - 1.0).abs() < 1e-4);
    }
}
