//! Ableton / Bitwig `Polymer`-style Quick Strip module cards and labeled semantic
//! control pods shared across the Sound Rack (`RackLensView`) and Insert Effect (`EffectDeckView`) lenses.
//!
//! Zero hardcoded RGBA values (all colors sourced strictly from `&Theme`), balanced scissor clips
//! via `DisplayList::with_clip`, and full direct-manipulation `HitTarget` co-emission.
use super::module_tag_accent;
use super::visuals::{draw_module_visual, draw_quick_card_plot};
use crate::display::{trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitTarget, RackHit};
use crate::theme::{Color, Theme};
use crate::widgets::param_pill_strip::ControlHitDomain;
use crate::widgets::primitives::{draw_glass_top_sheen, eval_cubic_bezier};
use crate::widgets::{draw_pod_control_grid, param_pill_strip_height, pod_control_grid_metrics};
use cadence_app::view::{
    ControlPodView, ControlView, RackInsertCardView, RackLensView, RackQuickCableView,
    RackQuickCardView, RackTab, VoiceRackView,
};

/// Compute the height needed for a horizontal row of labeled semantic pods along the bottom
/// of a focused Rack module or Effect deck, reserving >= 54% of `avail_h` for the primary 2D plot.
pub(crate) fn semantic_pods_height(
    pods: &[ControlPodView],
    avail_w: f32,
    avail_h: f32,
    theme: &Theme,
) -> f32 {
    if pods.is_empty() || avail_w < 120.0 || avail_h < 108.0 {
        return 0.0;
    }
    let s = theme.ui_scale();
    let pod_gap = (6.0 * s).round().max(4.0);
    let pod_hdr_h = (16.0 * s).round().max(14.0);
    let cell_h = param_pill_strip_height(theme);
    let total_weight: f32 = pods
        .iter()
        .map(|p| (p.controls.len().clamp(1, 6) as f32).max(1.0))
        .sum();
    let usable_w = (avail_w - pod_gap * pods.len().saturating_sub(1) as f32).max(64.0);
    let mut max_rows = 1usize;
    let mut cell_gap_y = (3.5 * s).round().max(3.0);
    for pod in pods {
        if pod.controls.is_empty() {
            continue;
        }
        let weight = (pod.controls.len().clamp(1, 6) as f32).max(1.0);
        let pod_w = (usable_w * (weight / total_weight.max(1.0)) - 10.0).max(52.0);
        let m =
            pod_control_grid_metrics(pod_w, pod.controls.len(), Some(pod.controls.len()), theme);
        cell_gap_y = m.gap_y;
        max_rows = max_rows.max(m.rows);
    }

    let ideal_h = pod_hdr_h
        + 10.0
        + max_rows as f32 * cell_h
        + max_rows.saturating_sub(1) as f32 * cell_gap_y;
    let min_multi_h = if max_rows >= 2 {
        pod_hdr_h + 10.0 + max_rows as f32 * 34.0 + max_rows.saturating_sub(1) as f32 * cell_gap_y
    } else {
        pod_hdr_h + cell_h + 8.0
    };
    let max_budget = (avail_h * 0.46).max(min_multi_h);
    ideal_h.min(max_budget)
}

/// Render a horizontal row of labeled semantic control pods (`WAVE & PITCH` | `UNISON & PHASE`,
/// `FILTER` | `RHYTHMIC GROOVE`, `DYNAMICS` | `OUTPUT & MIX`, etc.).
pub(crate) fn draw_semantic_pods_row(
    dl: &mut DisplayList,
    area: Rect,
    pods: &[ControlPodView],
    domain: ControlHitDomain,
    focused: bool,
    theme: &Theme,
) {
    if area.is_empty() || pods.is_empty() {
        return;
    }
    dl.with_clip(area, |dl| {
        let s = theme.ui_scale();
        let pod_gap = (6.0 * s).round().max(4.0);
        let total_weight: f32 = pods
            .iter()
            .map(|p| (p.controls.len().clamp(1, 6) as f32).max(1.0))
            .sum::<f32>()
            .max(1.0);
        let usable_w = (area.w - pod_gap * pods.len().saturating_sub(1) as f32).max(0.0);
        if usable_w < 48.0 {
            return;
        }

        let mut x = area.x;
        for (idx, pod) in pods.iter().enumerate() {
            let pod_w = if idx + 1 == pods.len() {
                (area.right() - x).max(0.0)
            } else {
                let rem_pods = (pods.len() - 1 - idx) as f32;
                let max_allow = (area.right() - x - rem_pods * (44.0 + pod_gap)).max(42.0);
                let weight = (pod.controls.len().clamp(1, 6) as f32).max(1.0);
                (usable_w * (weight / total_weight))
                    .floor()
                    .clamp(42.0, max_allow)
            };
            if pod_w < 40.0 {
                break;
            }
            let pod_rect = Rect::new(x, area.y, pod_w, area.h);
            draw_single_pod(
                dl,
                pod_rect,
                pod.title,
                &pod.controls,
                domain,
                Some(pod.controls.len().max(1)),
                focused,
                theme,
            );
            x += pod_w + pod_gap;
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn draw_single_pod(
    dl: &mut DisplayList,
    rect: Rect,
    title: &str,
    controls: &[ControlView],
    domain: ControlHitDomain,
    max_cols: Option<usize>,
    focused: bool,
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }
    dl.quad_full(
        rect,
        QuadStyle::gradient(
            theme.dimmed(theme.surface.recessed, theme.opacity.solid),
            theme.dimmed(theme.surface.canvas, theme.opacity.strong),
        )
        .with_radius(theme.radii.panel)
        .with_border(theme.border.hairline, theme.stroke.hairline),
    );
    let inner = rect.inset(5.0, 4.0);
    if inner.is_empty() {
        return;
    }
    let cap_font = theme.font.micro;
    let cap_h = (14.0 * theme.ui_scale()).clamp(12.0, 17.0);
    let (hdr, body) = inner.split_top(cap_h);
    let max_cap = (hdr.w / theme.char_width(cap_font)).floor().max(4.0) as usize;
    dl.text(
        Rect::new(hdr.x + 2.0, hdr.y, (hdr.w - 4.0).max(0.0), hdr.h),
        trim_label(title, max_cap),
        cap_font,
        true,
        theme.text.muted,
        TextAlign::Left,
    );
    let grid_rect = Rect::new(body.x, body.y + 1.0, body.w, (body.h - 1.0).max(0.0));
    draw_pod_control_grid(dl, grid_rect, controls, domain, max_cols, focused, theme);
}

/// Render the focused single Rack module Drill-In stage:
/// - Compact `← Circuit` drill-out breadcrumb bar + `Patchbay ↗` jump
/// - Primary 2D module visualizer on the upper-left stage
/// - Labeled bottom semantic core synthesis pods (`WAVE & PITCH` | `UNISON & PHASE`, etc.)
/// - Dedicated right-side `PATCH SENDS & ROUTING` pod whenever cable attenuverters or routing exist.
pub(super) fn draw_focused_rack_module_stage(
    dl: &mut DisplayList,
    area: Rect,
    view: &RackLensView,
    rack: &VoiceRackView,
    focused: bool,
    theme: &Theme,
) {
    if area.is_empty() {
        return;
    }

    // Compact Drill-In return bar (`← Circuit` + active module title + `Patchbay ↗`).
    let area = if area.h >= 136.0 && rack.modules.len() > 1 {
        let hdr_h = theme.scale_px(22.0);
        let (bar, rest) = area.split_top(hdr_h);
        draw_drill_in_breadcrumb_bar(dl, bar, rack, theme);
        Rect::new(rest.x, rest.y + 4.0, rest.w, (rest.h - 4.0).max(0.0))
    } else {
        area
    };

    let show_right_routing = rack.routing_pod.is_some() && area.w >= 460.0;
    let (left_stage, right_stage) = if show_right_routing {
        let rw = (area.w * 0.30).clamp(164.0, 288.0);
        let lw = (area.w - rw - 6.0).max(180.0);
        (
            Rect::new(area.x, area.y, lw, area.h),
            Some(Rect::new(area.x + lw + 6.0, area.y, rw, area.h)),
        )
    } else {
        (area, None)
    };

    // Fallback pod if a module had non-chain controls that didn't populate `core_pods`,
    // plus narrow-viewport (`area.w < 460`) fold-in of `PATCH SENDS & ROUTING` + `Bus Out`
    // so cable attenuverters and bus routing never vanish on split panes.
    let mut combined_pods: Vec<ControlPodView> = Vec::new();
    let pods_slice: &[ControlPodView] = if show_right_routing && !rack.core_pods.is_empty() {
        &rack.core_pods
    } else {
        if !rack.core_pods.is_empty() {
            combined_pods.extend(rack.core_pods.iter().cloned());
        } else {
            let non_chain: Vec<ControlView> = view
                .controls
                .iter()
                .filter(|c| !c.is_chain_item)
                .cloned()
                .collect();
            if !non_chain.is_empty() {
                combined_pods.push(ControlPodView {
                    title: "PARAMETERS",
                    controls: non_chain,
                });
            }
        }
        if !show_right_routing {
            if let Some(r_pod) = &rack.routing_pod {
                let mut r_ctrls = r_pod.controls.clone();
                if let Some(bus) = &rack.bus_out_control {
                    if !r_ctrls.iter().any(|c| c.control_index == bus.control_index) {
                        r_ctrls.push(bus.clone());
                    }
                }
                if !r_ctrls.is_empty() {
                    combined_pods.push(ControlPodView {
                        title: r_pod.title,
                        controls: r_ctrls,
                    });
                }
            }
        }
        &combined_pods
    };

    let pods_h = semantic_pods_height(pods_slice, left_stage.w, left_stage.h, theme);
    if pods_h > 0.0 && left_stage.h >= pods_h + 64.0 {
        let vis_h = (left_stage.h - pods_h - 5.0).max(56.0);
        let vis_rect = Rect::new(left_stage.x, left_stage.y, left_stage.w, vis_h);
        let pods_rect = Rect::new(left_stage.x, vis_rect.bottom() + 5.0, left_stage.w, pods_h);
        draw_module_visual(dl, vis_rect, &rack.visual, theme);
        draw_semantic_pods_row(
            dl,
            pods_rect,
            pods_slice,
            ControlHitDomain::Rack,
            focused,
            theme,
        );
    } else {
        draw_module_visual(dl, left_stage, &rack.visual, theme);
    }

    if let (Some(r_rect), Some(r_pod)) = (right_stage, &rack.routing_pod) {
        draw_routing_sidebar_pod(
            dl,
            r_rect,
            r_pod,
            rack.bus_out_control.as_ref(),
            focused,
            theme,
        );
    }
}

fn draw_routing_sidebar_pod(
    dl: &mut DisplayList,
    rect: Rect,
    pod: &ControlPodView,
    bus_out: Option<&ControlView>,
    focused: bool,
    theme: &Theme,
) {
    dl.quad_full(
        rect,
        QuadStyle::gradient(
            theme.dimmed(theme.surface.recessed, theme.opacity.solid),
            theme.dimmed(theme.surface.canvas, theme.opacity.solid),
        )
        .with_radius(theme.radii.panel)
        .with_border(theme.border.hairline, theme.stroke.hairline),
    );
    let inner = rect.inset(6.0, 5.0);
    if inner.is_empty() {
        return;
    }
    dl.with_clip(inner, |dl| {
        let cap_font = theme.font.micro;
        let (hdr, _) = inner.split_top(16.0);
        let max_cap = (hdr.w / theme.char_width(cap_font)).floor().max(6.0) as usize;
        dl.text(
            hdr,
            trim_label(pod.title, max_cap),
            cap_font,
            true,
            theme.accent.modulation,
            TextAlign::Left,
        );
        dl.fill(
            Rect::new(inner.x, hdr.bottom() + 1.0, inner.w, 1.0),
            theme.border.hairline,
        );

        let body_top = hdr.bottom() + 4.0;
        let bus_h = if bus_out.is_some() && inner.bottom() - body_top >= 48.0 {
            24.0
        } else {
            0.0
        };
        let cables_rect = Rect::new(
            inner.x,
            body_top,
            inner.w,
            (inner.bottom() - body_top - if bus_h > 0.0 { bus_h + 4.0 } else { 0.0 }).max(0.0),
        );

        if pod.controls.is_empty() {
            dl.text(
                cables_rect.inset(2.0, 4.0),
                "No patchbay cables attached",
                theme.font.caption,
                false,
                theme.text.muted,
                TextAlign::Left,
            );
        } else {
            draw_pod_control_grid(
                dl,
                cables_rect,
                &pod.controls,
                ControlHitDomain::Rack,
                Some(2),
                focused,
                theme,
            );
        }

        if let (true, Some(bus)) = (bus_h > 0.0, bus_out) {
            let bus_rect = Rect::new(inner.x, inner.bottom() - bus_h, inner.w, bus_h);
            dl.fill(
                Rect::new(bus_rect.x, bus_rect.y, bus_rect.w, 1.0),
                theme.border.hairline,
            );
            let row = Rect::new(bus_rect.x, bus_rect.y + 3.0, bus_rect.w, bus_h - 3.0);
            let font = theme.font.caption;
            let cw = theme.char_width(font);
            dl.text(
                Rect::new(row.x + 2.0, row.y, 58.0, row.h),
                "Bus Out",
                font,
                false,
                theme.text.muted,
                TextAlign::Left,
            );
            let pill_w = (row.w - 64.0).clamp(48.0, 148.0);
            let pill = Rect::new(
                row.right() - pill_w,
                row.y + 1.0,
                pill_w,
                (row.h - 2.0).max(14.0),
            );
            let (pbg, pborder, pfg) = theme.pill_colors(theme.accent.routing, false);
            dl.panel(
                pill,
                pbg,
                pborder,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.none,
            );
            let lbl = format!("{} ▸", bus.display);
            let max_c = ((pill.w - 10.0) / cw).floor().max(3.0) as usize;
            dl.text(
                pill.inset(4.0, 0.0),
                trim_label(&lbl, max_c),
                font,
                true,
                pfg,
                TextAlign::Center,
            );
            dl.push_hit_rect(row, HitTarget::Rack(RackHit::ControlRow(bus.control_index)));
        }
    });
}

/// Render the Ableton / Bitwig `Polymer`-style Quick Strip (`Rack Strip`):
/// side-by-side self-contained per-module cards (clickable module header + interactive 2D display
/// on top + that module's own rotary dials / discrete switches along the bottom) plus a compact
/// right-end `OUT` strip.
pub(super) fn draw_rack_quick_strip(
    dl: &mut DisplayList,
    area: Rect,
    rack: &VoiceRackView,
    chain_effects: &[RackInsertCardView],
    rack_strip_scroll: usize,
    focused: bool,
    theme: &Theme,
) {
    if area.is_empty() {
        return;
    }
    if rack.quick_cards.is_empty() {
        // Blank modular zone with zero synthesis modules: show live scope + global Rack output pod.
        let out_pods = if rack.quick_out_controls.is_empty() {
            Vec::new()
        } else {
            vec![ControlPodView {
                title: "RACK OUTPUT",
                controls: rack.quick_out_controls.clone(),
            }]
        };
        let pods_h = semantic_pods_height(&out_pods, area.w, area.h, theme);
        if pods_h > 0.0 && area.h >= pods_h + 56.0 {
            let vis_h = (area.h - pods_h - 5.0).max(48.0);
            draw_module_visual(
                dl,
                Rect::new(area.x, area.y, area.w, vis_h),
                &rack.visual,
                theme,
            );
            draw_semantic_pods_row(
                dl,
                Rect::new(area.x, area.y + vis_h + 5.0, area.w, pods_h),
                &out_pods,
                ControlHitDomain::Rack,
                focused,
                theme,
            );
        } else {
            draw_module_visual(dl, area, &rack.visual, theme);
        }
        return;
    }

    let has_cables = !rack.quick_cables.is_empty();
    let gap = if has_cables {
        theme.scale_px(18.0)
    } else {
        theme.scale_px(6.0).max(4.0)
    };
    let show_out = (!rack.quick_out_controls.is_empty() || !chain_effects.is_empty())
        && area.w >= theme.scale_px(320.0);
    let out_w = if show_out {
        (area.w * 0.15).clamp(theme.scale_px(84.0), theme.scale_px(136.0))
    } else {
        0.0
    };
    let cards_area_w = if show_out {
        (area.w - out_w - gap).max(120.0)
    } else {
        area.w
    };
    let cards_area = Rect::new(area.x, area.y, cards_area_w, area.h);

    let total_cards = rack.quick_cards.len();
    let min_card_w = theme.scale_px(152.0);
    let fit_cards =
        (((cards_area.w + gap) / (min_card_w + gap)).floor() as usize).clamp(1, total_cards);
    let overflows = total_cards > fit_cards;
    let arrow_gutter = if overflows { theme.scale_px(18.0) } else { 0.0 };
    let max_first = total_cards.saturating_sub(fit_cards);
    let first = if overflows {
        rack_strip_scroll.min(max_first)
    } else {
        0
    };
    let visible_cards = &rack.quick_cards[first..(first + fit_cards).min(total_cards)];
    let vis_len = visible_cards.len().max(1);

    // Reserve a quiet bottom wire rail whenever any non-adjacent or backward cable spans
    // across multiple cards so wires route neatly underneath without crossing 2D plots/dials.
    let has_long_cable = has_cables
        && rack.quick_cables.iter().any(|c| {
            let src_i = visible_cards
                .iter()
                .position(|vc| vc.module_id == c.from_module);
            let dst_i = match c.to_module {
                Some(to_id) => visible_cards.iter().position(|vc| vc.module_id == to_id),
                None if show_out => Some(vis_len),
                None => None,
            };
            matches!((src_i, dst_i), (Some(s), Some(d)) if d != s + 1)
        });
    let bottom_rail_h = if has_long_cable && area.h >= 140.0 {
        theme.scale_px(12.0)
    } else {
        0.0
    };
    let cards_h = (cards_area.h - bottom_rail_h).max(60.0);

    let strip_rect = Rect::new(
        cards_area.x + arrow_gutter,
        cards_area.y,
        (cards_area.w - arrow_gutter * 2.0).max(60.0),
        cards_h,
    );

    if overflows {
        let has_left = first > 0;
        let has_right = first < max_first;
        let left_r = Rect::new(cards_area.x, cards_area.y, arrow_gutter - 2.0, cards_h);
        let right_r = Rect::new(
            cards_area.right() - arrow_gutter + 2.0,
            cards_area.y,
            arrow_gutter - 2.0,
            cards_h,
        );
        let draw_scroll_arrow = |dl: &mut DisplayList, r: Rect, glyph: &str, enabled: bool| {
            let pill_h = theme.scale_px(36.0).min(r.h);
            let pill_r = Rect::new(r.x, r.y + (r.h - pill_h) * 0.5, r.w, pill_h);
            if enabled {
                let (bg, border, fg) = theme.pill_colors(theme.accent.focus, false);
                dl.panel(
                    pill_r,
                    bg,
                    border,
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.subtle,
                );
                dl.text(pill_r, glyph, theme.font.small, true, fg, TextAlign::Center);
            } else {
                dl.panel(
                    pill_r,
                    theme.surface.recessed,
                    theme.border.hairline,
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.none,
                );
                dl.text(
                    pill_r,
                    glyph,
                    theme.font.small,
                    false,
                    theme.dimmed(theme.text.muted, theme.opacity.ghost),
                    TextAlign::Center,
                );
            }
        };
        draw_scroll_arrow(dl, left_r, "◀", has_left);
        if has_left {
            dl.push_hit_rect(
                left_r,
                HitTarget::Rack(RackHit::ScrollQuickStrip {
                    target_first: first.saturating_sub(1),
                }),
            );
        }
        draw_scroll_arrow(dl, right_r, "▶", has_right);
        if has_right {
            dl.push_hit_rect(
                right_r,
                HitTarget::Rack(RackHit::ScrollQuickStrip {
                    target_first: (first + 1).min(max_first),
                }),
            );
        }
    }

    let card_w =
        ((strip_rect.w - gap * vis_len.saturating_sub(1) as f32) / vis_len as f32).max(60.0);

    let mut card_rects: Vec<(u16, Rect)> = Vec::with_capacity(visible_cards.len());
    for (idx, card) in visible_cards.iter().enumerate() {
        let cx = strip_rect.x + idx as f32 * (card_w + gap);
        let crect = Rect::new(cx, strip_rect.y, card_w, strip_rect.h);
        card_rects.push((card.module_id, crect));
        draw_quick_module_card(dl, crect, card, focused, theme);
    }

    let out_rect = if show_out {
        let r = Rect::new(cards_area.right() + gap, area.y, out_w, cards_h);
        draw_quick_out_strip(
            dl,
            r,
            &rack.quick_out_controls,
            chain_effects,
            focused,
            theme,
        );
        Some(r)
    } else {
        None
    };

    if has_cables {
        draw_quick_circuit_wires(
            dl,
            &card_rects,
            out_rect,
            &rack.quick_cables,
            area.bottom() - bottom_rail_h * 0.5,
            theme,
        );
    }
}

/// Draw quiet cubic Bézier audio & CV patch wires plus flush border-pin circular jacks
/// connecting visible Macro Circuit cards and the right-end `OUT` strip.
fn draw_quick_circuit_wires(
    dl: &mut DisplayList,
    card_rects: &[(u16, Rect)],
    out_rect: Option<Rect>,
    cables: &[RackQuickCableView],
    rail_y: f32,
    theme: &Theme,
) {
    if card_rects.is_empty() || cables.is_empty() {
        return;
    }
    let out_slot = card_rects.len();
    let mut active_wires: Vec<(usize, Rect, usize, Rect, bool)> = Vec::new();
    for c in cables {
        let Some(src_idx) = card_rects.iter().position(|(id, _)| *id == c.from_module) else {
            continue;
        };
        let dst = match c.to_module {
            Some(to_id) => card_rects
                .iter()
                .position(|(id, _)| *id == to_id)
                .map(|i| (i, card_rects[i].1)),
            None => out_rect.map(|r| (out_slot, r)),
        };
        if let Some((dst_idx, dst_r)) = dst {
            active_wires.push((src_idx, card_rects[src_idx].1, dst_idx, dst_r, c.is_cv));
        }
    }
    if active_wires.is_empty() {
        return;
    }

    let mut out_counts: Vec<usize> = vec![0; card_rects.len() + 1];
    let mut in_counts: Vec<usize> = vec![0; card_rects.len() + 1];
    let mut long_idx = 0usize;

    let mut pins: Vec<(f32, f32, Color)> = Vec::with_capacity(active_wires.len() * 2);

    for &(src_idx, src_r, dst_idx, dst_r, is_cv) in &active_wires {
        let base_col = if is_cv {
            theme.accent.modulation
        } else {
            theme.accent.routing
        };
        let wire_col = theme.dimmed(base_col, theme.opacity.prominent);
        let width = if is_cv { 1.35 } else { 1.65 };

        if dst_idx == src_idx + 1 {
            // Direct left-to-right gap between adjacent cards (or last card -> OUT).
            let out_ord = out_counts[src_idx];
            out_counts[src_idx] += 1;
            let in_ord = in_counts[dst_idx];
            in_counts[dst_idx] += 1;

            let y0 = (src_r.y + src_r.h * 0.34 + out_ord as f32 * 14.0)
                .clamp(src_r.y + 24.0, src_r.bottom() - 14.0);
            let y1 = (dst_r.y + dst_r.h * 0.34 + in_ord as f32 * 14.0)
                .clamp(dst_r.y + 24.0, dst_r.bottom() - 14.0);
            let x0 = src_r.right();
            let x1 = dst_r.x;
            let span = (x1 - x0).abs().max(8.0);
            let mut pts = [(0.0_f32, 0.0_f32); 12];
            for (i, pt) in pts.iter_mut().enumerate() {
                let t = i as f32 / 11.0;
                let p = eval_cubic_bezier(
                    [x0, y0],
                    [x0 + span * 0.52, y0],
                    [x1 - span * 0.52, y1],
                    [x1, y1],
                    t,
                );
                *pt = (p[0], p[1]);
            }
            dl.polyline(&pts, width, wire_col, theme.glow.subtle, None);
            pins.push((x0, y0, base_col));
            pins.push((x1, y1, base_col));
        } else {
            // Non-adjacent / backward jump: sweep cleanly along bottom wire rail with zero plot overlap.
            let lane_y = rail_y + (long_idx % 3) as f32 * 2.5 - 2.5;
            long_idx += 1;
            let x0 = src_r.right();
            let y0 = (src_r.bottom() - 16.0 - (long_idx % 2) as f32 * 8.0).max(src_r.y + 24.0);
            let x1 = dst_r.x;
            let y1 = (dst_r.bottom() - 16.0 - (long_idx % 2) as f32 * 8.0).max(dst_r.y + 24.0);
            let x_out = x0 + 6.0;
            let x_in = x1 - 6.0;
            let soft_col = theme.dimmed(base_col, theme.opacity.secondary);

            let mut pts: Vec<(f32, f32)> = Vec::with_capacity(20);
            for i in 0..=6 {
                let t = i as f32 / 6.0;
                let p =
                    eval_cubic_bezier([x0, y0], [x_out, y0], [x_out, lane_y], [x_out, lane_y], t);
                pts.push((p[0], p[1]));
            }
            pts.push((x_in, lane_y));
            for i in 1..=6 {
                let t = i as f32 / 6.0;
                let p = eval_cubic_bezier([x_in, lane_y], [x_in, lane_y], [x_in, y1], [x1, y1], t);
                pts.push((p[0], p[1]));
            }
            dl.polyline(&pts, width * 0.9, soft_col, theme.glow.subtle, None);
            pins.push((x0, y0, base_col));
            pins.push((x1, y1, base_col));
        }
    }

    // Crisp circular border-pin jacks drawn cleanly on top of card edges.
    for (px, py, col) in pins {
        let outer = Rect::new(px - 3.5, py - 3.5, 7.0, 7.0);
        dl.panel(
            outer,
            theme.surface.canvas,
            theme.border.subtle,
            3.5,
            theme.stroke.hairline,
            theme.glow.none,
        );
        let dot = Rect::new(px - 1.8, py - 1.8, 3.6, 3.6);
        dl.rounded(dot, col, 1.8);
    }
}

fn draw_drill_in_breadcrumb_bar(
    dl: &mut DisplayList,
    bar: Rect,
    rack: &VoiceRackView,
    theme: &Theme,
) {
    if bar.is_empty() {
        return;
    }
    dl.with_clip(bar, |dl| {
        let font = theme.font.caption;
        let cw = theme.char_width(font).max(1.0);
        let pill_h = (bar.h - 2.0).clamp(16.0, 22.0);
        let pill_y = bar.y + (bar.h - pill_h) * 0.5;

        // 1. Left: clickable `[← Circuit]` return button (slot 0).
        let back_lbl = "← Circuit";
        let back_w = (back_lbl.chars().count() as f32 * cw + theme.scale_px(14.0))
            .clamp(theme.scale_px(64.0), theme.scale_px(108.0));
        let back_rect = Rect::new(bar.x, pill_y, back_w.min(bar.w), pill_h);
        let (bbg, bbdr, bfg) = theme.pill_colors(theme.accent.focus, false);
        dl.panel(
            back_rect,
            bbg,
            bbdr,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.subtle,
        );
        dl.text(back_rect, back_lbl, font, true, bfg, TextAlign::Center);
        dl.push_hit_rect(back_rect, HitTarget::Rack(RackHit::ModulePill(0)));

        // 2. Right: clickable `[Patchbay ↗]` quick jump pill.
        let pb_lbl = "Patchbay ↗";
        let pb_w = (pb_lbl.chars().count() as f32 * cw + theme.scale_px(14.0))
            .clamp(theme.scale_px(68.0), theme.scale_px(116.0));
        let module = rack
            .modules
            .iter()
            .find(|m| m.active && m.module_id.is_some());
        let bypass_w = theme.scale_px(44.0);
        let show_bypass = module.is_some() && bar.w >= back_w + bypass_w + theme.scale_px(8.0);
        let show_pb = bar.w >= back_w + pb_w + bypass_w + theme.scale_px(40.0);
        let right_edge = if show_pb {
            let pb_rect = Rect::new(bar.right() - pb_w, pill_y, pb_w, pill_h);
            dl.panel(
                pb_rect,
                theme.surface.recessed,
                theme.border.hairline,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.none,
            );
            dl.text(
                pb_rect,
                pb_lbl,
                font,
                false,
                theme.text.secondary,
                TextAlign::Center,
            );
            dl.push_hit_rect(pb_rect, HitTarget::Rack(RackHit::Tab(RackTab::Patchbay)));
            pb_rect.x - 8.0
        } else {
            bar.right()
        };

        // 3. Center-left: active drilled module trail (`Zone › Module`).
        let mut right_edge = right_edge;
        if let Some((module_id, bypassed)) = module
            .filter(|_| show_bypass)
            .and_then(|m| m.module_id.map(|id| (id, m.bypassed)))
        {
            let rect = Rect::new(right_edge - bypass_w, pill_y, bypass_w, pill_h);
            let (bg, border, fg) = theme.pill_colors(theme.accent.warning_key, bypassed);
            dl.panel(
                rect,
                bg,
                border,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.none,
            );
            dl.text(rect, "BYP", font, true, fg, TextAlign::Center);
            dl.push_hit_rect(rect, HitTarget::Rack(RackHit::ModuleBypass(module_id)));
            right_edge = rect.x - theme.scale_px(8.0);
        }
        let mid_x = back_rect.right() + 8.0;
        let mid_w = (right_edge - mid_x).max(0.0);
        if mid_w >= 40.0 {
            let active_mod = rack
                .modules
                .iter()
                .find(|m| m.active)
                .map(|m| format!("{} · {}", m.tag, m.label))
                .unwrap_or_default();
            let crumb = if rack.zone_count > 1 && !rack.active_zone_name.is_empty() {
                format!("{}  ›  {active_mod}", rack.active_zone_name)
            } else {
                active_mod
            };
            let max_c = (mid_w / cw).floor().max(4.0) as usize;
            dl.text(
                Rect::new(mid_x, bar.y, mid_w, bar.h),
                trim_label(&crumb, max_c),
                font,
                true,
                theme.text.secondary,
                TextAlign::Left,
            );
        }
    });
}

/// Multi-zone Kit Voice Macro Grid (`BD`, `SD`, `CP`, `CH`, `OH`, …): click any voice card
/// to jump directly into that zone's Macro Circuit.
pub(super) fn draw_kit_zone_macro_grid(
    dl: &mut DisplayList,
    area: Rect,
    rack: &VoiceRackView,
    theme: &Theme,
) {
    if area.is_empty() || rack.zones.is_empty() {
        return;
    }
    dl.with_clip(area, |dl| {
        let gap = theme.scale_px(8.0);
        let min_col_w = theme.scale_px(164.0);
        let cols = (((area.w + gap) / (min_col_w + gap)).floor() as usize).clamp(2, 4);
        let rows = rack.zones.len().div_ceil(cols).max(1);
        let card_w = ((area.w - gap * (cols - 1) as f32) / cols as f32).max(80.0);
        let ideal_h = theme.scale_px(88.0);
        let max_row_h = ((area.h - gap * rows.saturating_sub(1) as f32) / rows as f32).max(52.0);
        let card_h = ideal_h.min(max_row_h);

        let font = theme.font.small;
        let cap_font = theme.font.caption;
        let cw = theme.char_width(font).max(1.0);
        let ccw = theme.char_width(cap_font).max(1.0);

        for (idx, z) in rack.zones.iter().enumerate() {
            let col = idx % cols;
            let row = idx / cols;
            let cx = area.x + col as f32 * (card_w + gap);
            let cy = area.y + row as f32 * (card_h + gap);
            if cy + 28.0 > area.bottom() {
                break;
            }
            let rect = Rect::new(cx, cy, card_w, card_h.min((area.bottom() - cy).max(0.0)));
            let accent = super::zones::zone_source_accent(z, theme);
            let display_accent = if z.audible {
                accent
            } else {
                theme.badges.bypass
            };
            let border = if z.selected {
                theme.focus_ring(display_accent)
            } else {
                theme.border.hairline
            };
            dl.quad_full(
                rect,
                QuadStyle::gradient(theme.surface.elevated, theme.surface.recessed)
                    .with_radius(theme.radii.panel)
                    .with_border(
                        border,
                        if z.selected {
                            theme.stroke.focus
                        } else {
                            theme.stroke.hairline
                        },
                    )
                    .with_emissive(if z.selected && z.audible {
                        theme.glow.subtle
                    } else {
                        theme.glow.none
                    }),
            );
            dl.rounded(
                Rect::new(rect.x + 6.0, rect.y + 1.0, (rect.w - 12.0).max(8.0), 2.0),
                theme.dimmed(
                    display_accent,
                    if !z.audible {
                        0.38
                    } else if z.selected {
                        0.95
                    } else {
                        0.72
                    },
                ),
                1.0,
            );
            dl.push_hit_rect(rect, HitTarget::Rack(RackHit::KitZoneCard(idx)));

            let inner = rect.inset(8.0, 6.0);
            if inner.is_empty() {
                continue;
            }
            dl.with_clip(inner, |dl| {
                let hdr_h = theme.scale_px(18.0);
                let (hdr, rest) = inner.split_top(hdr_h);

                // Key range pill on left (`C2`).
                let key_w = (z.note_range.chars().count() as f32 * ccw + 10.0)
                    .clamp(24.0, (hdr.w * 0.36).max(24.0));
                let key_r = Rect::new(hdr.x, hdr.y + 1.0, key_w, (hdr.h - 2.0).max(12.0));
                let (kbg, kbdr, kfg) = theme.pill_colors(display_accent, z.selected && z.audible);
                dl.panel(
                    key_r,
                    kbg,
                    kbdr,
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.none,
                );
                dl.text(key_r, &z.note_range, cap_font, true, kfg, TextAlign::Center);

                // Compact clickable `M` and `S` toggles on the far right of each Kit zone card.
                let ms_btn_w = theme.scale_px(16.0);
                let ms_gap = theme.scale_px(3.0);
                let show_ms = hdr.w >= theme.scale_px(96.0);
                let mut right_edge = hdr.right();
                if show_ms {
                    let s_r = Rect::new(
                        right_edge - ms_btn_w,
                        hdr.y + 1.0,
                        ms_btn_w,
                        (hdr.h - 2.0).max(12.0),
                    );
                    let m_r = Rect::new(
                        s_r.x - ms_gap - ms_btn_w,
                        hdr.y + 1.0,
                        ms_btn_w,
                        (hdr.h - 2.0).max(12.0),
                    );
                    if z.solo {
                        let (bg, bdr, fg) = theme.pill_colors(theme.accent.warning_key, true);
                        dl.panel(
                            s_r,
                            bg,
                            bdr,
                            theme.radii.badge,
                            theme.stroke.hairline,
                            theme.glow.subtle,
                        );
                        dl.text(s_r, "S", cap_font, true, fg, TextAlign::Center);
                    } else {
                        dl.panel(
                            s_r,
                            theme.surface.recessed,
                            theme.border.hairline,
                            theme.radii.badge,
                            0.8,
                            theme.glow.none,
                        );
                        dl.text(
                            s_r,
                            "S",
                            cap_font,
                            false,
                            theme.text.muted,
                            TextAlign::Center,
                        );
                    }
                    dl.push_hit_rect(s_r, HitTarget::Rack(RackHit::ZoneSolo(idx)));

                    if z.muted {
                        let (bg, bdr, fg) = theme.pill_colors(theme.accent.alert, true);
                        dl.panel(
                            m_r,
                            bg,
                            bdr,
                            theme.radii.badge,
                            theme.stroke.hairline,
                            theme.glow.subtle,
                        );
                        dl.text(m_r, "M", cap_font, true, fg, TextAlign::Center);
                    } else {
                        dl.panel(
                            m_r,
                            theme.surface.recessed,
                            theme.border.hairline,
                            theme.radii.badge,
                            0.8,
                            theme.glow.none,
                        );
                        dl.text(
                            m_r,
                            "M",
                            cap_font,
                            false,
                            theme.text.muted,
                            TextAlign::Center,
                        );
                    }
                    dl.push_hit_rect(m_r, HitTarget::Rack(RackHit::ZoneMute(idx)));
                    right_edge = m_r.x - ms_gap;
                }

                // Optional choke badge (`C1`) beside M/S when space permits.
                let choke_w = if z.choke_group.is_some() && (right_edge - key_r.right()) >= 64.0 {
                    theme.scale_px(22.0)
                } else {
                    0.0
                };
                if let Some(choke) = z.choke_group {
                    if choke_w > 0.0 {
                        let cr = Rect::new(
                            right_edge - choke_w,
                            hdr.y + 1.0,
                            choke_w,
                            (hdr.h - 2.0).max(12.0),
                        );
                        let (cbg, _, cfg) = theme.pill_colors(theme.accent.warning_key, false);
                        dl.rounded(cr, cbg, theme.radii.badge);
                        dl.text(
                            cr,
                            format!("C{choke}"),
                            cap_font,
                            true,
                            cfg,
                            TextAlign::Center,
                        );
                        right_edge = cr.x - ms_gap;
                    }
                }

                let name_x = key_r.right() + 6.0;
                let name_w = (right_edge - name_x - 2.0).max(12.0);
                let max_n = (name_w / cw).floor().max(2.0) as usize;
                dl.text(
                    Rect::new(name_x, hdr.y, name_w, hdr.h),
                    trim_label(&z.name, max_n),
                    font,
                    z.audible,
                    if z.audible {
                        theme.text.primary
                    } else {
                        theme.text.muted
                    },
                    TextAlign::Left,
                );

                if rest.h >= 16.0 {
                    let line1_h = (rest.h * 0.5).clamp(13.0, 18.0);
                    let meta = format!(
                        "{} · {} mod · {} wire{}",
                        z.source_tag,
                        z.module_count,
                        z.cable_count,
                        if z.cable_count == 1 { "" } else { "s" }
                    );
                    let max_m = (rest.w / ccw).floor().max(4.0) as usize;
                    dl.text(
                        Rect::new(rest.x, rest.y + 3.0, rest.w, line1_h),
                        trim_label(&meta, max_m),
                        cap_font,
                        false,
                        theme.text.secondary,
                        TextAlign::Left,
                    );
                    if rest.h >= 30.0 {
                        let detail = z
                            .sample_label
                            .as_deref()
                            .unwrap_or(z.voice_summary.as_str());
                        dl.text(
                            Rect::new(rest.x, rest.y + line1_h + 4.0, rest.w, line1_h),
                            trim_label(detail, max_m),
                            cap_font,
                            false,
                            theme.text.muted,
                            TextAlign::Left,
                        );
                    }
                }
            });
        }
    });
}

fn draw_quick_module_card(
    dl: &mut DisplayList,
    rect: Rect,
    card: &RackQuickCardView,
    focused: bool,
    theme: &Theme,
) {
    let accent: Color = if card.bypassed {
        theme.badges.bypass
    } else {
        module_tag_accent(card.kind, theme)
    };
    // Quiet resting frame: neutral hairline border + crisp 2px colored top accent rule.
    dl.quad_full(
        rect,
        QuadStyle::gradient(theme.surface.elevated, theme.surface.recessed)
            .with_radius(theme.radii.panel)
            .with_border(theme.border.hairline, theme.stroke.hairline),
    );
    draw_glass_top_sheen(dl, rect, theme.radii.panel, theme.glass.highlight);
    dl.rounded(
        Rect::new(rect.x + 6.0, rect.y + 1.0, (rect.w - 12.0).max(8.0), 2.0),
        theme.dimmed(
            accent,
            if card.bypassed {
                theme.opacity.ghost
            } else {
                theme.opacity.strong
            },
        ),
        1.0,
    );

    let inner = rect.inset(6.0, 5.0);
    if inner.is_empty() {
        return;
    }
    dl.with_clip(inner, |dl| {
        // 1. Clickable module header bar (switches focus directly into that module's focused tab!).
        let hdr_h = theme.scale_px(20.0).min(inner.h);
        let (hdr, body) = inner.split_top(hdr_h);
        dl.push_hit_rect(hdr, HitTarget::Rack(RackHit::ModulePill(card.pill_slot)));

        let tag_font = theme.font.caption;
        let title_font = theme.font.small;
        let tag_text = if card.bypassed { "BYP" } else { card.tag };
        let tag_w = (tag_text.chars().count() as f32 * theme.char_width(tag_font) + 8.0)
            .clamp(24.0, (hdr.w * 0.34).max(24.0));
        let tag_rect = Rect::new(hdr.x, hdr.y + 2.0, tag_w, (hdr_h - 4.0).max(12.0));
        let (tbg, tborder, tfg) = theme.pill_colors(accent, card.bypassed);
        dl.panel(
            tag_rect,
            tbg,
            tborder,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.none,
        );
        dl.text(tag_rect, tag_text, tag_font, true, tfg, TextAlign::Center);
        if card.bypassed {
            dl.push_hit_rect(
                tag_rect,
                HitTarget::Rack(RackHit::ModuleBypass(card.module_id)),
            );
        }

        let sub_lbl = if card.subtitle.is_empty() {
            "↗".to_string()
        } else {
            format!("{} ↗", card.subtitle)
        };
        let sub_font = theme.font.caption;
        let sub_w =
            (sub_lbl.chars().count() as f32 * theme.char_width(sub_font) + 4.0).min(hdr.w * 0.44);
        let title_x = tag_rect.right() + 5.0;
        let title_w = (hdr.right() - sub_w - title_x - 3.0).max(16.0);
        let max_t = (title_w / theme.char_width(title_font)).floor().max(3.0) as usize;
        dl.text(
            Rect::new(title_x, hdr.y, title_w, hdr_h),
            trim_label(&card.title, max_t),
            title_font,
            !card.bypassed,
            if card.bypassed {
                theme.text.muted
            } else {
                accent
            },
            TextAlign::Left,
        );
        let max_s = (sub_w / theme.char_width(sub_font)).floor().max(2.0) as usize;
        let sub_rect = Rect::new(hdr.right() - sub_w, hdr.y, sub_w, hdr_h);
        dl.text(
            sub_rect,
            trim_label(&sub_lbl, max_s),
            sub_font,
            false,
            theme.text.secondary,
            TextAlign::Right,
        );
        if matches!(
            card.visual,
            cadence_app::view::ModuleVisualView::Sampler { .. }
        ) && !card.subtitle.is_empty()
        {
            dl.push_hit_rect(
                sub_rect,
                HitTarget::Rack(RackHit::OpenSampleDeck {
                    module_id: card.module_id,
                }),
            );
        }

        if body.h < 32.0 {
            return;
        }

        // 2. Partition card body into upper interactive 2D plot + lower per-module dials cluster,
        //    using the shared `pod_control_grid_metrics` SPOT so multi-row wrapping never hides
        //    pinned controls (e.g., VCO `Tune`, Env `Release`) in narrow or short tiles.
        let grid = if card.controls.is_empty() {
            None
        } else {
            Some(pod_control_grid_metrics(
                body.w,
                card.controls.len(),
                Some(card.controls.len()),
                theme,
            ))
        };
        let dial_rows = grid.map_or(0, |m| m.rows);
        let cell_h = param_pill_strip_height(theme);
        let gap_y = grid.map_or(3.0, |m| m.gap_y);
        let min_plot_h = theme.scale_px(32.0);
        let dials_h = if dial_rows == 0 {
            0.0
        } else {
            let ideal_h =
                dial_rows as f32 * cell_h + dial_rows.saturating_sub(1) as f32 * gap_y + 4.0;
            let min_multi_h = if dial_rows >= 2 {
                // Guarantee enough height for every wrapped row (>= 30px per row) before yielding
                // extra vertical room to the plot.
                dial_rows as f32 * 30.0 + dial_rows.saturating_sub(1) as f32 * gap_y + 4.0
            } else {
                cell_h + 4.0
            };
            let max_dials_h = (body.h - min_plot_h - 4.0).max(0.0);
            let preferred_cap = (body.h * if dial_rows >= 2 { 0.64 } else { 0.54 })
                .max(min_multi_h)
                .min(max_dials_h);
            ideal_h.min(preferred_cap)
        };
        let plot_h = (body.h - dials_h - 4.0).max(24.0);

        let plot_box = Rect::new(body.x, body.y + 2.0, body.w, plot_h);
        dl.panel(
            plot_box,
            theme.dimmed(theme.surface.canvas, theme.opacity.strong),
            theme.border.hairline,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.none,
        );
        draw_quick_card_plot(
            dl,
            plot_box.inset(4.0, 3.0),
            Some(card.pill_slot),
            &card.visual,
            theme,
        );

        if let Some(m) = grid {
            if body.bottom() - plot_box.bottom() >= 28.0 {
                let dials_top = plot_box.bottom() + 4.0;
                dl.fill(
                    Rect::new(body.x, dials_top - 2.0, body.w, 1.0),
                    theme.border.hairline,
                );
                let dials_rect = Rect::new(
                    body.x,
                    dials_top,
                    body.w,
                    (body.bottom() - dials_top).max(0.0),
                );
                draw_pod_control_grid(
                    dl,
                    dials_rect,
                    &card.controls,
                    ControlHitDomain::Rack,
                    Some(m.cols),
                    focused,
                    theme,
                );
            }
        }
    });
}

fn draw_quick_out_strip(
    dl: &mut DisplayList,
    rect: Rect,
    controls: &[ControlView],
    chain_effects: &[RackInsertCardView],
    focused: bool,
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }
    if chain_effects.is_empty() || rect.h < 136.0 {
        let max_cols = if rect.w >= 122.0 && controls.len() >= 4 {
            2
        } else {
            1
        };
        draw_single_pod(
            dl,
            rect,
            "OUT",
            controls,
            ControlHitDomain::Rack,
            Some(max_cols),
            focused,
            theme,
        );
        return;
    }

    // Stereo FX chain inserts stack cleanly above the OUT dials inside the right-end strip.
    let pill_h = theme.scale_px(18.0);
    let shown_fx = chain_effects.len().min(3);
    let fx_box_h =
        (theme.scale_px(16.0) + shown_fx as f32 * (pill_h + 3.0) + 10.0).min(rect.h * 0.42);
    let (fx_rect, out_rect) = rect.split_top(fx_box_h);

    dl.quad_full(
        fx_rect,
        QuadStyle::gradient(
            theme.dimmed(theme.surface.recessed, theme.opacity.solid),
            theme.dimmed(theme.surface.canvas, theme.opacity.strong),
        )
        .with_radius(theme.radii.panel)
        .with_border(theme.border.hairline, theme.stroke.hairline),
    );
    let fx_inner = fx_rect.inset(5.0, 4.0);
    if !fx_inner.is_empty() {
        dl.with_clip(fx_inner, |dl| {
            let cap_font = theme.font.micro;
            let (hdr, body) = fx_inner.split_top(theme.scale_px(13.0));
            dl.text(
                hdr,
                "BUS FX",
                cap_font,
                true,
                theme.text.muted,
                TextAlign::Left,
            );
            let mut y = body.y + 2.0;
            let cw = theme.char_width(cap_font).max(1.0);
            for ins in chain_effects.iter().take(shown_fx) {
                if y + pill_h > fx_inner.bottom() + 0.5 {
                    break;
                }
                let pr = Rect::new(body.x, y, body.w, pill_h);
                let accent = if ins.bypassed {
                    theme.badges.bypass
                } else {
                    theme.accent.routing
                };
                let (bg, bdr, fg) = theme.pill_colors(accent, false);
                dl.panel(
                    pr,
                    bg,
                    bdr,
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.none,
                );
                let max_c = ((pr.w - 8.0) / cw).floor().max(3.0) as usize;
                let lbl = if ins.bypassed {
                    format!("⊘ {}", ins.name)
                } else {
                    ins.name.clone()
                };
                dl.text(
                    pr.inset(4.0, 0.0),
                    trim_label(&lbl, max_c),
                    cap_font,
                    !ins.bypassed,
                    fg,
                    TextAlign::Center,
                );
                dl.push_hit_rect(pr, HitTarget::Rack(RackHit::ChainEffect(ins.device_id)));
                y += pill_h + 3.0;
            }
        });
    }

    let dials_rect = Rect::new(
        out_rect.x,
        out_rect.y + 4.0,
        out_rect.w,
        (out_rect.h - 4.0).max(0.0),
    );
    let max_cols = if dials_rect.w >= 122.0 && controls.len() >= 4 {
        2
    } else {
        1
    };
    draw_single_pod(
        dl,
        dials_rect,
        "OUT",
        controls,
        ControlHitDomain::Rack,
        Some(max_cols),
        focused,
        theme,
    );
}
