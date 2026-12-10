//! Ableton / Bitwig `Polymer`-style Quick Strip module cards and labeled semantic
//! control pods shared across the Rack (`InstrumentDeckView`) and Insert Effect (`EffectDeckView`) decks.
//!
//! Zero hardcoded RGBA values (all colors sourced strictly from `&Theme`), balanced scissor clips
//! via `DisplayList::with_clip`, and full direct-manipulation `HitTarget` co-emission.
use super::module_tag_accent;
use super::visuals::{draw_module_visual, draw_quick_card_plot};
use crate::decks::object::ControlHitDomain;
use crate::display::{trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitTarget, RackHit};
use crate::theme::{Color, Theme};
use crate::widgets::primitives::draw_glass_top_sheen;
use crate::widgets::{draw_pod_control_grid, param_pill_strip_height};
use cadence_app::view::{
    ControlPodView, ControlView, InstrumentDeckView, RackDeckView, RackQuickCardView,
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
    let s = theme.ui_scale().clamp(0.85, 1.50);
    let pod_gap = (6.0 * s).round().max(4.0);
    let pod_hdr_h = (16.0 * s).round().max(14.0);
    let cell_h = param_pill_strip_height(theme);
    let cell_gap_y = (4.0 * s).round().max(3.0);
    let min_col_w = theme.scale_px(66.0).clamp(58.0, 96.0);

    let total_weight: f32 = pods
        .iter()
        .map(|p| (p.controls.len().clamp(1, 6) as f32).max(1.0))
        .sum();
    let usable_w = (avail_w - pod_gap * pods.len().saturating_sub(1) as f32).max(64.0);

    let mut max_rows = 1usize;
    for pod in pods {
        if pod.controls.is_empty() {
            continue;
        }
        let weight = (pod.controls.len().clamp(1, 6) as f32).max(1.0);
        let pod_w = (usable_w * (weight / total_weight.max(1.0)) - 12.0).max(56.0);
        let cols =
            (((pod_w + 4.0) / (min_col_w + 4.0)).floor() as usize).clamp(1, pod.controls.len());
        max_rows = max_rows.max(pod.controls.len().div_ceil(cols));
    }

    let ideal_h =
        pod_hdr_h + 8.0 + max_rows as f32 * cell_h + max_rows.saturating_sub(1) as f32 * cell_gap_y;
    let max_budget = (avail_h * 0.44).max(pod_hdr_h + cell_h + 6.0);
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
        let s = theme.ui_scale().clamp(0.85, 1.50);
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
                None,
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
            theme.dimmed(theme.surface.recessed, 0.92),
            theme.dimmed(theme.surface.canvas, 0.88),
        )
        .with_radius(theme.radii.panel)
        .with_border(theme.border.hairline, 1.0),
    );
    let inner = rect.inset(5.0, 4.0);
    if inner.is_empty() {
        return;
    }
    let cap_font = (theme.font.small - 1.5).max(8.5);
    let cap_h = (14.0 * theme.ui_scale().clamp(0.85, 1.50)).clamp(12.0, 17.0);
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

/// Render the focused single Rack module stage:
/// - Primary 2D module visualizer (+ corner `DRY SCOPE` inset) on the upper-left stage
/// - Labeled bottom semantic core synthesis pods (`WAVE & PITCH` | `UNISON & PHASE`, etc.)
/// - Dedicated right-side `PATCH SENDS & ROUTING` pod whenever cable attenuverters or routing exist.
pub(super) fn draw_focused_rack_module_stage(
    dl: &mut DisplayList,
    area: Rect,
    view: &InstrumentDeckView,
    rack: &RackDeckView,
    focused: bool,
    theme: &Theme,
) {
    if area.is_empty() {
        return;
    }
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
            theme.dimmed(theme.surface.recessed, 0.94),
            theme.dimmed(theme.surface.canvas, 0.90),
        )
        .with_radius(theme.radii.panel)
        .with_border(theme.border.hairline, 1.0),
    );
    let inner = rect.inset(6.0, 5.0);
    if inner.is_empty() {
        return;
    }
    dl.with_clip(inner, |dl| {
        let cap_font = (theme.font.small - 1.5).max(8.5);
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
                theme.font.small - 1.0,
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
            let font = (theme.font.small - 0.5).max(9.0);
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
            dl.panel(pill, pbg, pborder, theme.radii.badge, 1.0, 0.0);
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
    rack: &RackDeckView,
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

    let gap = theme.scale_px(6.0).max(4.0);
    let show_out = !rack.quick_out_controls.is_empty() && area.w >= theme.scale_px(320.0);
    let out_w = if show_out {
        (area.w * 0.14).clamp(theme.scale_px(76.0), theme.scale_px(124.0))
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
    let min_card_w = theme.scale_px(152.0).clamp(128.0, 210.0);
    let fit_cards =
        (((cards_area.w + gap) / (min_card_w + gap)).floor() as usize).clamp(1, total_cards);
    let overflows = total_cards > fit_cards;
    let arrow_gutter = if overflows { 14.0 } else { 0.0 };
    let first = if overflows {
        rack_strip_scroll.min(total_cards - fit_cards)
    } else {
        0
    };
    let strip_rect = Rect::new(
        cards_area.x + arrow_gutter,
        cards_area.y,
        (cards_area.w - arrow_gutter * 2.0).max(60.0),
        cards_area.h,
    );

    if overflows {
        let has_left = first > 0;
        let has_right = first + fit_cards < total_cards;
        dl.text(
            Rect::new(cards_area.x, cards_area.y, arrow_gutter, cards_area.h),
            "◀",
            theme.font.small,
            has_left,
            if has_left {
                theme.accent.focus
            } else {
                theme.dimmed(theme.text.muted, 0.35)
            },
            TextAlign::Center,
        );
        dl.text(
            Rect::new(
                cards_area.right() - arrow_gutter,
                cards_area.y,
                arrow_gutter,
                cards_area.h,
            ),
            "▶",
            theme.font.small,
            has_right,
            if has_right {
                theme.accent.focus
            } else {
                theme.dimmed(theme.text.muted, 0.35)
            },
            TextAlign::Center,
        );
    }

    let visible_cards = &rack.quick_cards[first..(first + fit_cards).min(total_cards)];
    let vis_len = visible_cards.len().max(1);
    let card_w =
        ((strip_rect.w - gap * vis_len.saturating_sub(1) as f32) / vis_len as f32).max(60.0);

    for (idx, card) in visible_cards.iter().enumerate() {
        let cx = strip_rect.x + idx as f32 * (card_w + gap);
        let crect = Rect::new(cx, strip_rect.y, card_w, strip_rect.h);
        draw_quick_module_card(dl, crect, card, focused, theme);
    }

    if show_out {
        let out_rect = Rect::new(cards_area.right() + gap, area.y, out_w, area.h);
        draw_quick_out_strip(dl, out_rect, &rack.quick_out_controls, focused, theme);
    }
}

fn draw_quick_module_card(
    dl: &mut DisplayList,
    rect: Rect,
    card: &RackQuickCardView,
    focused: bool,
    theme: &Theme,
) {
    let accent: Color = module_tag_accent(card.kind, theme);
    // Quiet resting frame: neutral hairline border + crisp 2px colored top accent rule.
    dl.quad_full(
        rect,
        QuadStyle::gradient(theme.surface.elevated, theme.surface.recessed)
            .with_radius(theme.radii.panel)
            .with_border(theme.border.hairline, 1.0),
    );
    draw_glass_top_sheen(dl, rect, theme.radii.panel, theme.glass.highlight);
    dl.rounded(
        Rect::new(rect.x + 6.0, rect.y + 1.0, (rect.w - 12.0).max(8.0), 2.0),
        theme.dimmed(accent, 0.82),
        1.0,
    );

    let inner = rect.inset(6.0, 5.0);
    if inner.is_empty() {
        return;
    }
    dl.with_clip(inner, |dl| {
        // 1. Clickable module header bar (switches focus directly into that module's focused tab!).
        let hdr_h = theme.scale_px(20.0).clamp(17.0, 26.0).min(inner.h);
        let (hdr, body) = inner.split_top(hdr_h);
        dl.push_hit_rect(hdr, HitTarget::Rack(RackHit::ModulePill(card.pill_slot)));

        let tag_font = (theme.font.small - 1.8).max(8.2);
        let title_font = (theme.font.small - 0.3).max(9.5);
        let tag_w = (card.tag.chars().count() as f32 * theme.char_width(tag_font) + 8.0)
            .clamp(24.0, (hdr.w * 0.34).max(24.0));
        let tag_rect = Rect::new(hdr.x, hdr.y + 2.0, tag_w, (hdr_h - 4.0).max(12.0));
        let (tbg, tborder, tfg) = theme.pill_colors(accent, false);
        dl.panel(tag_rect, tbg, tborder, theme.radii.badge, 0.9, 0.0);
        dl.text(tag_rect, card.tag, tag_font, true, tfg, TextAlign::Center);

        let sub_lbl = if card.subtitle.is_empty() {
            "↗".to_string()
        } else {
            format!("{} ↗", card.subtitle)
        };
        let sub_font = (theme.font.small - 1.5).max(8.5);
        let sub_w =
            (sub_lbl.chars().count() as f32 * theme.char_width(sub_font) + 4.0).min(hdr.w * 0.44);
        let title_x = tag_rect.right() + 5.0;
        let title_w = (hdr.right() - sub_w - title_x - 3.0).max(16.0);
        let max_t = (title_w / theme.char_width(title_font)).floor().max(3.0) as usize;
        dl.text(
            Rect::new(title_x, hdr.y, title_w, hdr_h),
            trim_label(&card.title, max_t),
            title_font,
            true,
            accent,
            TextAlign::Left,
        );
        let max_s = (sub_w / theme.char_width(sub_font)).floor().max(2.0) as usize;
        dl.text(
            Rect::new(hdr.right() - sub_w, hdr.y, sub_w, hdr_h),
            trim_label(&sub_lbl, max_s),
            sub_font,
            false,
            theme.text.secondary,
            TextAlign::Right,
        );

        if body.h < 32.0 {
            return;
        }

        // 2. Partition card body into upper interactive 2D plot + lower per-module dials cluster.
        let s = theme.ui_scale().clamp(0.85, 1.50);
        let min_col_w = theme.scale_px(60.0).clamp(52.0, 86.0);
        let max_cols = (((body.w + 4.0) / (min_col_w + 4.0)).floor() as usize)
            .clamp(1, card.controls.len().max(1));
        let dial_rows = if card.controls.is_empty() {
            0
        } else {
            card.controls.len().div_ceil(max_cols)
        };
        let cell_h = param_pill_strip_height(theme);
        let ideal_dials_h = if dial_rows == 0 {
            0.0
        } else {
            dial_rows as f32 * cell_h + dial_rows.saturating_sub(1) as f32 * (3.5 * s) + 6.0
        };
        let dials_h = ideal_dials_h.min((body.h * 0.54).max(cell_h + 4.0));
        let plot_h = (body.h - dials_h - 4.0).max(28.0);

        let plot_box = Rect::new(body.x, body.y + 2.0, body.w, plot_h);
        dl.panel(
            plot_box,
            theme.dimmed(theme.surface.canvas, 0.86),
            theme.border.hairline,
            theme.radii.badge,
            1.0,
            0.0,
        );
        draw_quick_card_plot(dl, plot_box.inset(4.0, 3.0), &card.visual, theme);

        if dial_rows > 0 && body.bottom() - plot_box.bottom() >= 30.0 {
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
                Some(max_cols),
                focused,
                theme,
            );
        }
    });
}

fn draw_quick_out_strip(
    dl: &mut DisplayList,
    rect: Rect,
    controls: &[ControlView],
    focused: bool,
    theme: &Theme,
) {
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
}
