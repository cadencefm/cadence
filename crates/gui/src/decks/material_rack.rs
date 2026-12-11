//! Material Rack Lens header, stage chip chain, typed side-input bar, collapsible
//! `Trace step` provenance ribbon, Lens-level bottom live monitors, and `Patchbay` DAG view.
//!
//! Shares the exact visual grammar and `cable_graph` SPOT of the Sound Rack Lens while
//! exposing musical composition stages (`Notes`, `Rhythm`, `Degrees`, `Values`, transforms,
//! variations), scoped authorship (`Source` / `Section` / `Visit` / `Local`), and live
//! pinned `OUT` monitoring.
use crate::decks::cable_graph::{draw_cable_graph, CableColumn, CableEdge, CableGraph, CableNode};
use crate::display::{trim_label, DisplayList, Rect, TextAlign};
use crate::hit::{HitTarget, PatternHit};
use crate::theme::{Color, Theme};
use cadence_app::layout::{MaterialEditScope, MaterialRackTab, TileId};
use cadence_app::view::{
    MaterialMonitorStripView, MaterialPatchbayView, MaterialRackView, MaterialSideInputPillView,
    MaterialStageChipView, MaterialStreamKind, MaterialTraceStageView, SourcePreviewKind,
};

/// Map a typed musical stream onto its semantic `&Theme` accent color.
pub(crate) fn stream_accent(kind: MaterialStreamKind, theme: &Theme) -> Color {
    match kind {
        MaterialStreamKind::Notes => theme.accent.focus,
        MaterialStreamKind::Rhythm => theme.accent.edit,
        MaterialStreamKind::Degrees => theme.accent.modulation,
        MaterialStreamKind::Normalized => theme.accent.audition,
    }
}

/// Draw the top Material Rack mode bar (`[Panel | Patchbay]` + `[Uses N]` + `[Trace]` +
/// edit scope pills + `[Fork]`/`[Reset]` + `[+ New]`).
pub(crate) fn draw_material_rack_mode_bar(
    dl: &mut DisplayList,
    bar: Rect,
    tile_id: TileId,
    mr: &MaterialRackView,
    theme: &Theme,
) {
    if bar.is_empty() {
        return;
    }
    dl.with_clip(bar, |dl| {
        let font = theme.font.caption;
        let cw = theme.char_width(font).max(1.0);
        let pad_x = theme.scale_px(10.0);
        let pill_h = (bar.h - theme.scale_px(6.0)).clamp(16.0, bar.h);
        let py = bar.y + (bar.h - pill_h) * 0.5;
        let gap = theme.scale_px(4.0);

        // Subtle hairline divider along bottom edge matching `draw_deck_tab_bar`.
        dl.fill(
            Rect::new(bar.x, bar.bottom() - 1.0, bar.w, 1.0),
            theme.border.hairline,
        );

        let mut x = bar.x;

        // 1. Mode Tabs (`Panel | Patchbay`).
        for tab in MaterialRackTab::ALL {
            let label = tab.label();
            let active = mr.tab == tab;
            let w = (label.chars().count() as f32 * cw + pad_x * 2.0)
                .clamp(theme.scale_px(52.0), theme.scale_px(96.0));
            if x + w > bar.right() {
                break;
            }
            let r = Rect::new(x, py, w, pill_h);
            if active {
                let (bg, border, fg) = theme.pill_colors(theme.accent.focus, true);
                dl.panel(r, bg, border, theme.radii.badge, 1.1, 0.14);
                dl.text(r, label, font, true, fg, TextAlign::Center);
            } else {
                dl.panel(
                    r,
                    theme.surface.recessed,
                    theme.border.hairline,
                    theme.radii.badge,
                    1.0,
                    0.0,
                );
                dl.text(
                    r,
                    label,
                    font,
                    false,
                    theme.text.secondary,
                    TextAlign::Center,
                );
            }
            dl.push_hit_rect(
                r,
                HitTarget::Pattern(PatternHit::MaterialTab { tile: tile_id, tab }),
            );
            x += w + gap;
        }

        // Right-aligned action cluster (`[+ New]`, `[Fork]` / `[Reset]`, scope pills, `[Trace]`, `[Uses N]`).
        let mut rx = bar.right();

        // `[+ New]`
        let new_lbl = "+ New";
        let new_w = (new_lbl.chars().count() as f32 * cw + pad_x * 1.4).max(theme.scale_px(48.0));
        if rx - new_w >= x + gap {
            rx -= new_w;
            let r = Rect::new(rx, py, new_w, pill_h);
            dl.panel(
                r,
                theme.surface.elevated,
                theme.border.hairline,
                theme.radii.badge,
                1.0,
                0.0,
            );
            dl.text(
                r,
                new_lbl,
                font,
                true,
                theme.text.secondary,
                TextAlign::Center,
            );
            dl.push_hit_rect(
                r,
                HitTarget::Pattern(PatternHit::NewMaterialButton { tile: tile_id }),
            );
            rx -= gap;
        }

        // `[Reset]` when a visit/section override is active on the focused stage.
        if mr.has_active_scope_override {
            let rst_lbl = "Reset";
            let rst_w =
                (rst_lbl.chars().count() as f32 * cw + pad_x * 1.4).max(theme.scale_px(46.0));
            if rx - rst_w >= x + gap {
                rx -= rst_w;
                let r = Rect::new(rx, py, rst_w, pill_h);
                let (bg, _, fg) = theme.pill_colors(theme.badges.bypass, false);
                dl.panel(
                    r,
                    bg,
                    theme.subtle_border(theme.badges.bypass),
                    theme.radii.badge,
                    1.0,
                    0.0,
                );
                dl.text(r, rst_lbl, font, true, fg, TextAlign::Center);
                dl.push_hit_rect(
                    r,
                    HitTarget::Pattern(PatternHit::ClearScopeOverride {
                        tile: tile_id,
                        authored_node: mr.focused_authored_id,
                    }),
                );
                rx -= gap;
            }
        }

        // `[Fork]` / `[Fork Visit]` / `[Fork Sec]`
        let fork_lbl = match mr.edit_scope {
            MaterialEditScope::ThisVisit(_) => "Fork Visit",
            MaterialEditScope::SharedSection(_) => "Fork Sec",
            MaterialEditScope::SharedSource | MaterialEditScope::PlacementLocal(_) => "Fork",
        };
        let fork_w = (fork_lbl.chars().count() as f32 * cw + pad_x * 1.4).max(theme.scale_px(44.0));
        if rx - fork_w >= x + gap {
            rx -= fork_w;
            let r = Rect::new(rx, py, fork_w, pill_h);
            dl.panel(
                r,
                theme.surface.recessed,
                theme.border.hairline,
                theme.radii.badge,
                1.0,
                0.0,
            );
            dl.text(
                r,
                fork_lbl,
                font,
                false,
                theme.text.secondary,
                TextAlign::Center,
            );
            dl.push_hit_rect(
                r,
                HitTarget::Pattern(PatternHit::ForkCopy {
                    tile: tile_id,
                    node_id: mr.focused_stage_id,
                }),
            );
            rx -= gap;
        }

        // `[Trace]` toggle
        let trace_lbl = "Trace";
        let trace_w =
            (trace_lbl.chars().count() as f32 * cw + pad_x * 1.4).max(theme.scale_px(46.0));
        if rx - trace_w >= x + gap {
            rx -= trace_w;
            let r = Rect::new(rx, py, trace_w, pill_h);
            if mr.trace_open {
                let (bg, bdr, fg) = theme.pill_colors(theme.accent.audition, true);
                dl.panel(r, bg, bdr, theme.radii.badge, 1.0, 0.10);
                dl.text(r, trace_lbl, font, true, fg, TextAlign::Center);
            } else {
                dl.panel(
                    r,
                    theme.surface.recessed,
                    theme.border.hairline,
                    theme.radii.badge,
                    1.0,
                    0.0,
                );
                dl.text(
                    r,
                    trace_lbl,
                    font,
                    false,
                    theme.text.secondary,
                    TextAlign::Center,
                );
            }
            dl.push_hit_rect(
                r,
                HitTarget::Pattern(PatternHit::TraceToggle { tile: tile_id }),
            );
            rx -= gap;
        }

        // `[Uses N]` badge (only when referenced by at least 1 Score placement)
        if mr.uses_count > 0 {
            let uses_lbl = format!("Uses {}", mr.uses_count);
            let uses_w =
                (uses_lbl.chars().count() as f32 * cw + pad_x * 1.4).max(theme.scale_px(50.0));
            if rx - uses_w >= x + gap {
                rx -= uses_w;
                let r = Rect::new(rx, py, uses_w, pill_h);
                let col = if mr.uses_count >= 2 {
                    theme.accent.warning_key
                } else {
                    theme.accent.focus
                };
                let (bg, _, fg) = theme.pill_colors(col, false);
                dl.panel(r, bg, theme.subtle_border(col), theme.radii.badge, 1.0, 0.0);
                dl.text(r, uses_lbl, font, true, fg, TextAlign::Center);
                dl.push_hit_rect(
                    r,
                    HitTarget::Pattern(PatternHit::UsesBadge {
                        node_id: mr.focused_stage_id,
                    }),
                );
                rx -= gap;
            }
        }

        // Middle cluster: explicit authorship scope pills (`Source | Section | Visit | Local`).
        let mut scopes: Vec<(&str, MaterialEditScope, Color)> = Vec::with_capacity(4);
        scopes.push((
            "Source",
            MaterialEditScope::SharedSource,
            theme.accent.focus,
        ));
        if let Some((sec_id, _)) = &mr.available_section {
            scopes.push((
                "Section",
                MaterialEditScope::SharedSection(*sec_id),
                theme.accent.modulation,
            ));
        }
        if let Some((inst_id, _)) = &mr.available_visit {
            scopes.push((
                "Visit",
                MaterialEditScope::ThisVisit(*inst_id),
                theme.accent.override_bar,
            ));
        }
        if let Some(pid) = mr.available_placement {
            scopes.push((
                "Local",
                MaterialEditScope::PlacementLocal(pid),
                theme.accent.edit,
            ));
        }

        if scopes.len() > 1 {
            x += theme.scale_px(6.0);
            for (lbl, scope, col) in scopes {
                let w = (lbl.chars().count() as f32 * cw + pad_x * 1.2).max(theme.scale_px(44.0));
                if x + w > rx {
                    break;
                }
                let r = Rect::new(x, py, w, pill_h);
                let active = mr.edit_scope == scope;
                if active {
                    let (bg, bdr, fg) = theme.pill_colors(col, true);
                    dl.panel(r, bg, bdr, theme.radii.badge, 1.0, 0.10);
                    dl.text(r, lbl, font, true, fg, TextAlign::Center);
                } else {
                    dl.panel(
                        r,
                        theme.surface.recessed,
                        theme.border.hairline,
                        theme.radii.badge,
                        1.0,
                        0.0,
                    );
                    dl.text(r, lbl, font, false, theme.text.muted, TextAlign::Center);
                }
                dl.push_hit_rect(
                    r,
                    HitTarget::Pattern(PatternHit::EditScope {
                        tile: tile_id,
                        scope,
                    }),
                );
                x += w + theme.scale_px(3.0);
            }
        }
    });
}

/// Draw the horizontal clickable Material stage chip strip (`[NOTES · Chord] → [FOLLOW · Pad] → [ARP · OUT] [+ Stage]`).
pub(crate) fn draw_material_stage_strip(
    dl: &mut DisplayList,
    row: Rect,
    tile_id: TileId,
    mr: &MaterialRackView,
    deck_focused: bool,
    theme: &Theme,
) {
    if row.is_empty() {
        return;
    }
    dl.with_clip(row, |dl| {
        let font = theme.font.caption;
        let cw = theme.char_width(font).max(1.0);
        let chip_h = (row.h - theme.scale_px(2.0)).clamp(20.0, row.h);
        let cy = row.y + (row.h - chip_h) * 0.5;
        let arrow_w = theme.scale_px(12.0);

        // Reserve rightmost `[+ Stage]` button so it is always reachable.
        let add_lbl = "+ Stage";
        let add_w = (add_lbl.chars().count() as f32 * cw + theme.scale_px(14.0))
            .clamp(theme.scale_px(56.0), theme.scale_px(92.0))
            .min(row.w * 0.25);
        let chips_right = (row.right() - add_w - theme.scale_px(5.0)).max(row.x);

        let mut x = row.x;
        let stage_count = mr.stages.len().max(1);
        let arrow_budget = arrow_w * (stage_count.saturating_sub(1)) as f32;
        let avail_for_chips = (chips_right - row.x - arrow_budget).max(theme.scale_px(60.0));
        let max_chip_w = (avail_for_chips / stage_count as f32)
            .clamp(theme.scale_px(76.0), theme.scale_px(210.0));

        for (idx, stage) in mr.stages.iter().enumerate() {
            if idx > 0 {
                if x + arrow_w > chips_right {
                    break;
                }
                let sym = if stage.is_side_source { "·" } else { "→" };
                dl.text(
                    Rect::new(x, cy, arrow_w, chip_h),
                    sym,
                    font,
                    false,
                    theme.text.muted,
                    TextAlign::Center,
                );
                x += arrow_w;
            }

            let desired_w = ((stage.kind_tag.len() + stage.name.chars().count() + 4) as f32 * cw
                + theme.scale_px(38.0))
            .clamp(theme.scale_px(86.0), max_chip_w);
            let w = desired_w.min((chips_right - x).max(0.0));
            if w < theme.scale_px(54.0) {
                break;
            }
            let chip_r = Rect::new(x, cy, w, chip_h);
            draw_stage_chip(dl, chip_r, tile_id, stage, deck_focused, theme);
            x += w;
        }

        // Rightmost `[+ Stage]` button.
        let add_r = Rect::new(
            (row.right() - add_w).max(x + theme.scale_px(4.0)),
            cy,
            add_w.min(row.right() - x),
            chip_h,
        );
        if add_r.w >= theme.scale_px(36.0) {
            let (bg, _, fg) = theme.pill_colors(theme.accent.focus, false);
            dl.panel(
                add_r,
                bg,
                theme.subtle_border(theme.accent.focus),
                theme.radii.badge,
                1.0,
                0.06,
            );
            dl.text(add_r, add_lbl, font, true, fg, TextAlign::Center);
            dl.push_hit_rect(
                add_r,
                HitTarget::Pattern(PatternHit::AddStage {
                    tile: tile_id,
                    anchor_node: mr.output_node_id,
                }),
            );
        }
    });
}

fn draw_stage_chip(
    dl: &mut DisplayList,
    r: Rect,
    tile_id: TileId,
    stage: &MaterialStageChipView,
    deck_focused: bool,
    theme: &Theme,
) {
    let col = if stage.bypassed {
        theme.badges.bypass
    } else {
        stream_accent(stage.stream_kind, theme)
    };
    let active = stage.active;
    let (bg, border, glow) = if active {
        let (pbg, pbdr, _) = theme.pill_colors(col, deck_focused);
        (pbg, pbdr, if deck_focused { 0.14 } else { 0.06 })
    } else {
        (theme.surface.recessed, theme.border.hairline, 0.0)
    };
    dl.panel(
        r,
        bg,
        border,
        theme.radii.badge,
        if active { 1.15 } else { 1.0 },
        glow,
    );

    // Left vertical semantic identity strip (matches Sound Rack chips & Material nodes).
    let strip_w = theme.scale_px(3.0).clamp(2.5, 4.0);
    dl.rounded(
        Rect::new(r.x + 1.0, r.y + 2.0, strip_w, (r.h - 4.0).max(2.0)),
        if stage.bypassed {
            theme.dimmed(col, 0.55)
        } else {
            col
        },
        1.5,
    );

    // Register base chip hit BEFORE right sub-buttons so sub-buttons win on top.
    dl.push_hit_rect(
        r,
        HitTarget::Pattern(PatternHit::StageChip {
            tile: tile_id,
            node_id: stage.id,
        }),
    );

    let font = theme.font.caption;
    let cw = theme.char_width(font).max(1.0);
    let mut right_x = r.right() - theme.scale_px(4.0);

    // Pin monitor toggle dot (or `OUT` badge for output stage) when chip is wide enough.
    if r.w >= theme.scale_px(108.0) {
        let pin_lbl = if stage.is_output {
            if stage.pinned_monitor {
                "OUT●"
            } else {
                "OUT"
            }
        } else if stage.pinned_monitor {
            "●"
        } else {
            "○"
        };
        let pin_w =
            (pin_lbl.chars().count() as f32 * cw + theme.scale_px(6.0)).max(theme.scale_px(16.0));
        let pin_h = (r.h - theme.scale_px(6.0)).clamp(12.0, r.h);
        let pin_r = Rect::new(right_x - pin_w, r.y + (r.h - pin_h) * 0.5, pin_w, pin_h);
        let pin_col = if stage.pinned_monitor {
            theme.accent.playhead
        } else {
            theme.text.muted
        };
        dl.text(
            pin_r,
            pin_lbl,
            font,
            stage.is_output,
            pin_col,
            TextAlign::Center,
        );
        dl.push_hit_rect(
            pin_r,
            HitTarget::Pattern(PatternHit::StageMonitorPin {
                tile: tile_id,
                node_id: stage.id,
            }),
        );
        right_x = pin_r.x - theme.scale_px(2.0);
    }

    // Inline `BYP` indicator pill strictly when this stage is bypassed (click to un-bypass).
    if stage.bypassed && r.w >= theme.scale_px(84.0) {
        let byp_lbl = "BYP";
        let byp_w = (byp_lbl.len() as f32 * cw + theme.scale_px(6.0)).max(theme.scale_px(24.0));
        let byp_h = (r.h - theme.scale_px(6.0)).clamp(12.0, r.h);
        let byp_r = Rect::new(right_x - byp_w, r.y + (r.h - byp_h) * 0.5, byp_w, byp_h);
        let (bbg, bbdr, bfg) = theme.pill_colors(theme.badges.bypass, true);
        dl.panel(byp_r, bbg, bbdr, theme.radii.badge, 0.9, 0.0);
        dl.text(byp_r, byp_lbl, font, true, bfg, TextAlign::Center);
        dl.push_hit_rect(
            byp_r,
            HitTarget::Pattern(PatternHit::StageBypass { node_id: stage.id }),
        );
        right_x = byp_r.x - theme.scale_px(3.0);
    }

    // Compact 8-bar sparkline on wider chips.
    if !stage.mini_activity.is_empty()
        && right_x - (r.x + strip_w + theme.scale_px(76.0)) >= theme.scale_px(24.0)
    {
        let spark_w = theme.scale_px(26.0);
        let spark_r = Rect::new(
            right_x - spark_w,
            r.y + theme.scale_px(5.0),
            spark_w,
            (r.h - theme.scale_px(10.0)).max(4.0),
        );
        let n = stage.mini_activity.len();
        let bw = (spark_r.w / n as f32).max(1.5);
        for (i, &mag) in stage.mini_activity.iter().enumerate() {
            if mag > 0.04 {
                let bh = (spark_r.h * mag).clamp(2.0, spark_r.h);
                dl.fill(
                    Rect::new(
                        spark_r.x + i as f32 * bw,
                        spark_r.bottom() - bh,
                        (bw - 1.0).max(1.0),
                        bh,
                    ),
                    theme.dimmed(col, if active { 0.85 } else { 0.55 }),
                );
            }
        }
        right_x = spark_r.x - theme.scale_px(4.0);
    }

    // Kind tag + stage name (+ optional VISIT/SEC badge).
    let mut lx = r.x + strip_w + theme.scale_px(5.0);
    let tag_w = (stage.kind_tag.len() as f32 * cw + theme.scale_px(4.0)).min((right_x - lx) * 0.45);
    if tag_w >= theme.scale_px(16.0) {
        dl.text(
            Rect::new(lx, r.y, tag_w, r.h),
            stage.kind_tag,
            font,
            true,
            if active { col } else { theme.dimmed(col, 0.78) },
            TextAlign::Left,
        );
        lx += tag_w + theme.scale_px(3.0);
    }

    let name_w = (right_x - lx).max(0.0);
    if name_w >= theme.scale_px(20.0) {
        let label = match stage.override_badge {
            Some(ov) => format!("{} [{ov}]", stage.name),
            None => stage.name.clone(),
        };
        let max_c = (name_w / cw).max(3.0) as usize;
        dl.text(
            Rect::new(lx, r.y, name_w, r.h),
            trim_label(&label, max_c),
            font,
            active,
            if active {
                theme.text.primary
            } else {
                theme.text.secondary
            },
            TextAlign::Left,
        );
    }
}

/// Draw inline typed side-input pills (`SIDE INPUTS: [Degrees · Harmony ⇄]`) for the focused stage.
pub(crate) fn draw_material_side_inputs_bar(
    dl: &mut DisplayList,
    row: Rect,
    tile_id: TileId,
    target_node: u64,
    side_inputs: &[MaterialSideInputPillView],
    theme: &Theme,
) {
    if row.is_empty() || side_inputs.is_empty() {
        return;
    }
    dl.with_clip(row, |dl| {
        let font = theme.font.caption;
        let cw = theme.char_width(font).max(1.0);
        let pill_h = (row.h - theme.scale_px(2.0)).clamp(15.0, row.h);
        let py = row.y + (row.h - pill_h) * 0.5;
        let mut x = row.x;

        let hdr = "SIDE INPUTS:";
        let hdr_w = hdr.len() as f32 * cw + theme.scale_px(6.0);
        dl.text(
            Rect::new(x, py, hdr_w, pill_h),
            hdr,
            font,
            true,
            theme.text.muted,
            TextAlign::Left,
        );
        x += hdr_w + theme.scale_px(4.0);

        for side in side_inputs {
            let col = stream_accent(side.stream_kind, theme);
            let lbl = format!("{} · {}", side.role_label, side.name);
            let swap_w = theme.scale_px(20.0);
            let w = (lbl.chars().count() as f32 * cw + theme.scale_px(16.0) + swap_w)
                .clamp(theme.scale_px(88.0), theme.scale_px(220.0));
            if x + w > row.right() {
                break;
            }
            let r = Rect::new(x, py, w, pill_h);
            let (bg, _, fg) = theme.pill_colors(col, false);
            dl.panel(r, bg, theme.subtle_border(col), theme.radii.badge, 1.0, 0.0);

            let body_r = Rect::new(r.x, r.y, (r.w - swap_w).max(12.0), r.h);
            let max_c = ((body_r.w - theme.scale_px(10.0)) / cw).max(4.0) as usize;
            dl.text(
                body_r.inset(theme.scale_px(5.0), 0.0),
                trim_label(&lbl, max_c),
                font,
                false,
                fg,
                TextAlign::Left,
            );
            dl.push_hit_rect(
                body_r,
                HitTarget::Pattern(PatternHit::SideInput {
                    tile: tile_id,
                    node_id: side.id,
                }),
            );

            let swap_r = Rect::new(body_r.right(), r.y, swap_w, r.h);
            dl.fill(
                Rect::new(swap_r.x, r.y + 3.0, 1.0, (r.h - 6.0).max(2.0)),
                theme.border.hairline,
            );
            dl.text(
                swap_r,
                "↔",
                font,
                true,
                theme.text.secondary,
                TextAlign::Center,
            );
            dl.push_hit_rect(
                swap_r,
                HitTarget::Pattern(PatternHit::SideInputSwap {
                    tile: tile_id,
                    target_node,
                    side_index: side.side_index,
                }),
            );

            x += w + theme.scale_px(5.0);
        }
    });
}

/// Draw the collapsible `Trace step` provenance ribbon powered by `cadence-core` trace APIs.
pub(crate) fn draw_material_trace_ribbon(
    dl: &mut DisplayList,
    row: Rect,
    tile_id: TileId,
    summary: Option<&str>,
    ribbon: &[MaterialTraceStageView],
    theme: &Theme,
) {
    if row.is_empty() || ribbon.is_empty() {
        return;
    }
    dl.with_clip(row, |dl| {
        dl.panel(
            row,
            theme.surface.recessed,
            theme.border.hairline,
            theme.radii.badge,
            1.0,
            0.0,
        );
        let font = theme.font.caption;
        let cw = theme.char_width(font).max(1.0);
        let inner = row.inset(theme.scale_px(6.0), theme.scale_px(2.0));
        let mut x = inner.x;

        if let Some(sum) = summary {
            let sw = (sum.chars().count() as f32 * cw + theme.scale_px(8.0)).min(inner.w * 0.34);
            dl.text(
                Rect::new(x, inner.y, sw, inner.h),
                trim_label(sum, (sw / cw).max(4.0) as usize),
                font,
                true,
                theme.accent.audition,
                TextAlign::Left,
            );
            x += sw + theme.scale_px(4.0);
        }

        let arrow_w = theme.scale_px(10.0);
        for (idx, st) in ribbon.iter().enumerate() {
            if idx > 0 {
                if x + arrow_w > inner.right() {
                    break;
                }
                dl.text(
                    Rect::new(x, inner.y, arrow_w, inner.h),
                    "→",
                    font,
                    false,
                    theme.text.muted,
                    TextAlign::Center,
                );
                x += arrow_w;
            }
            let step_disp = st.stage_step + 1;
            let lbl = format!("{} @{step_disp} · {}", st.name, st.status_text);
            let w = (lbl.chars().count() as f32 * cw + theme.scale_px(12.0))
                .clamp(theme.scale_px(68.0), theme.scale_px(190.0))
                .min((inner.right() - x).max(0.0));
            if w < theme.scale_px(42.0) {
                break;
            }
            let r = Rect::new(x, inner.y, w, inner.h);
            let col = if st.muted_here {
                theme.badges.bypass
            } else if st.active {
                theme.accent.focus
            } else {
                theme.text.secondary
            };
            if st.active || st.muted_here {
                let (bg, bdr, _) = theme.pill_colors(col, st.active);
                dl.panel(r, bg, bdr, theme.radii.badge, 1.0, 0.0);
            }
            let max_c = ((r.w - theme.scale_px(8.0)) / cw).max(4.0) as usize;
            dl.text(
                r.inset(theme.scale_px(4.0), 0.0),
                trim_label(&lbl, max_c),
                font,
                st.active || st.muted_here,
                col,
                TextAlign::Left,
            );
            dl.push_hit_rect(
                r,
                HitTarget::Pattern(PatternHit::TraceStep {
                    tile: tile_id,
                    node_id: st.node_id,
                    step: st.stage_step.max(0) as usize,
                }),
            );
            x += w;
        }
    });
}

/// Draw Lens-level bottom live monitor strips (`OUT` + optional user-pinned intermediate stages).
pub(crate) fn draw_material_monitors(
    dl: &mut DisplayList,
    area: Rect,
    tile_id: TileId,
    monitors: &[MaterialMonitorStripView],
    theme: &Theme,
) {
    if area.is_empty() || monitors.is_empty() {
        return;
    }
    dl.with_clip(area, |dl| {
        let row_h =
            (area.h / monitors.len() as f32).clamp(theme.scale_px(18.0), theme.scale_px(30.0));
        let font = theme.font.caption;
        let cw = theme.char_width(font).max(1.0);
        let label_w = theme.scale_px(124.0).min(area.w * 0.36);
        let unpin_w = theme.scale_px(18.0);

        for (idx, mon) in monitors.iter().enumerate() {
            let sy = area.y + idx as f32 * row_h;
            if sy + row_h * 0.5 > area.bottom() {
                break;
            }
            let row = Rect::new(area.x, sy, area.w, (row_h - theme.scale_px(2.0)).max(14.0));
            let col = if mon.is_output {
                theme.accent.playhead
            } else {
                stream_accent(mon.stream_kind, theme)
            };
            dl.panel(
                row,
                theme.surface.recessed,
                if mon.is_output {
                    theme.subtle_border(col)
                } else {
                    theme.border.hairline
                },
                theme.radii.badge,
                1.0,
                0.0,
            );

            let hdr_r = Rect::new(row.x, row.y, label_w, row.h);
            let badge_w = (mon.badge.len() as f32 * cw + theme.scale_px(8.0)).min(hdr_r.w * 0.38);
            let badge_r = Rect::new(
                hdr_r.x + theme.scale_px(4.0),
                hdr_r.y + theme.scale_px(2.0),
                badge_w,
                (hdr_r.h - theme.scale_px(4.0)).max(10.0),
            );
            let (bbg, _, bfg) = theme.pill_colors(col, mon.is_output);
            dl.rounded(badge_r, bbg, theme.radii.badge);
            dl.text(badge_r, mon.badge, font, true, bfg, TextAlign::Center);

            let name_x = badge_r.right() + theme.scale_px(4.0);
            let name_w = (hdr_r.right() - name_x - theme.scale_px(4.0)).max(0.0);
            if name_w >= theme.scale_px(16.0) {
                let max_c = (name_w / cw).max(3.0) as usize;
                dl.text(
                    Rect::new(name_x, hdr_r.y, name_w, hdr_r.h),
                    trim_label(&mon.name, max_c),
                    font,
                    mon.is_output,
                    theme.text.primary,
                    TextAlign::Left,
                );
            }
            dl.push_hit_rect(
                hdr_r,
                HitTarget::Pattern(PatternHit::MonitorHeader {
                    tile: tile_id,
                    node_id: mon.id,
                }),
            );

            let unpin_r = Rect::new(
                row.right() - unpin_w - theme.scale_px(2.0),
                row.y,
                unpin_w,
                row.h,
            );
            dl.text(
                unpin_r,
                "×",
                font,
                false,
                theme.text.muted,
                TextAlign::Center,
            );
            dl.push_hit_rect(
                unpin_r,
                HitTarget::Pattern(PatternHit::MonitorUnpin {
                    tile: tile_id,
                    node_id: mon.id,
                }),
            );

            let plot = Rect::new(
                hdr_r.right() + theme.scale_px(2.0),
                row.y + theme.scale_px(2.0),
                (unpin_r.x - hdr_r.right() - theme.scale_px(6.0)).max(1.0),
                (row.h - theme.scale_px(4.0)).max(1.0),
            );
            match &mon.kind {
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
                                col,
                                2.0,
                                0.16,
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
                                Rect::new(
                                    plot.x + i as f32 * sw + 1.0,
                                    ny,
                                    (sw - 2.0).max(3.0),
                                    3.5,
                                ),
                                col,
                                1.5,
                                0.18,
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
                    dl.polyline(&pts, 1.6, col, 0.18, Some((plot.bottom(), 0.14)));
                }
                _ => {}
            }
        }
    });
}

/// Draw the Material Rack `Patchbay` tab composing the shared `cable_graph.rs` SPOT renderer.
pub(crate) fn draw_material_patchbay(
    dl: &mut DisplayList,
    area: Rect,
    tile_id: TileId,
    pb: &MaterialPatchbayView,
    theme: &Theme,
) {
    if area.is_empty() || pb.nodes.is_empty() {
        return;
    }

    let col_count = pb.col_count.max(1);
    let col_titles: Vec<String> = (0..col_count)
        .map(|c| {
            if c == 0 && col_count > 1 {
                "SOURCES".into()
            } else if c + 1 == col_count {
                "OUTPUT".into()
            } else {
                format!("STAGE {c}")
            }
        })
        .collect();

    // Organize nodes into per-column buckets ordered by `row`.
    let mut by_col: Vec<Vec<usize>> = vec![Vec::new(); col_count];
    for (idx, n) in pb.nodes.iter().enumerate() {
        if n.col < col_count {
            by_col[n.col].push(idx);
        }
    }
    for bucket in &mut by_col {
        bucket.sort_by_key(|&idx| pb.nodes[idx].row);
    }

    // Precompute formatted detail strings and left-edge typed port jack descriptors per card.
    let details: Vec<String> = pb
        .nodes
        .iter()
        .map(|n| {
            let mut d = n.summary.clone();
            if n.pointer_count >= 2 {
                d.push_str(&format!("  ·  ×{}", n.pointer_count));
            }
            if n.is_output {
                d.push_str("  ·  OUT");
            }
            d
        })
        .collect();

    let input_jacks: Vec<Vec<(f32, Color)>> = pb
        .nodes
        .iter()
        .map(|n| {
            let count = n.inputs.len();
            n.inputs
                .iter()
                .enumerate()
                .map(|(idx, port)| {
                    let y = port_norm_y(idx, count);
                    (y, stream_accent(port.stream_kind, theme))
                })
                .collect()
        })
        .collect();

    let mut sel_col = None;
    let mut sel_row = 0usize;
    let columns: Vec<CableColumn<'_>> = by_col
        .iter()
        .enumerate()
        .map(|(col_idx, bucket)| {
            let nodes = bucket
                .iter()
                .map(|&idx| {
                    let n = &pb.nodes[idx];
                    if n.active {
                        sel_col = Some(n.col);
                        sel_row = n.row;
                    }
                    let col = stream_accent(n.stream_kind, theme);
                    let activity = n.mini_activity.iter().copied().fold(0.0_f32, f32::max);
                    let mut cn = CableNode::new(&n.name, n.kind_tag, &details[idx], col);
                    cn.activity = activity;
                    cn.selected = n.active;
                    cn.bypassed = n.bypassed;
                    cn.in_path = true;
                    cn.hit = Some(HitTarget::Pattern(PatternHit::PatchbayNode {
                        tile: tile_id,
                        node_id: n.id,
                    }));
                    cn.input_jacks = input_jacks[idx].as_slice();
                    cn.output_jack = Some(col);
                    cn
                })
                .collect();
            CableColumn::new(&col_titles[col_idx], nodes)
        })
        .collect();

    let edges: Vec<CableEdge<'_>> = pb
        .cables
        .iter()
        .map(|c| {
            let to_count = pb
                .nodes
                .iter()
                .find(|n| n.id == c.to_node)
                .map_or(1, |n| n.inputs.len().max(1));
            let to_y = port_norm_y(c.to_input_index, to_count);
            let col = stream_accent(c.stream_kind, theme);
            let label = c.is_side_input.then_some(c.role_label);
            let side_hit = c.is_side_input.then(|| {
                HitTarget::Pattern(PatternHit::PatchbaySidePort {
                    tile: tile_id,
                    target_node: c.to_node,
                    side_index: c.to_input_index.saturating_sub(1),
                })
            });
            CableEdge::new(
                c.from_col,
                c.from_row,
                c.to_col,
                c.to_row,
                col,
                c.highlighted,
            )
            .with_label(label)
            .with_dashed(c.bypassed)
            .with_selected(c.highlighted)
            .with_ports(0.5, to_y)
            .with_hit(side_hit)
        })
        .collect();

    let graph = CableGraph::new(&columns, &edges, sel_col, sel_row);
    draw_cable_graph(dl, area, &graph, theme);
}

#[inline]
fn port_norm_y(index: usize, count: usize) -> f32 {
    if count <= 1 {
        0.5
    } else {
        let t = index as f32 / (count - 1) as f32;
        0.26 + t * 0.48
    }
}
