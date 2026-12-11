//! Stereo Bus, Return, and Master Sound Rack Lens stage (`Incoming Sources → Stereo FX Chain → Out Strip`).
//!
//! Zero hardcoded RGBA, zero arithmetic on `FontTokens`, proportional `theme.scale_px(...)`
//! geometry, and strictly balanced scissor clips via `DisplayList::with_clip`.
use super::cards::{draw_semantic_pods_row, semantic_pods_height};
use crate::decks::object::ControlHitDomain;
use crate::display::{trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitTarget, RackHit};
use crate::theme::{Color, Theme};
use crate::widgets::primitives::draw_glass_top_sheen;
use crate::widgets::studio::{GrMeter, MeterOrientation, StereoMeter};
use crate::widgets::{CardShell, HStack, VStack};
use cadence_app::view::{
    BusRackView, ControlPodView, RackInsertCardView, RackLensView, RackRole, UiModeKind,
};

fn role_accent(role: RackRole, theme: &Theme) -> Color {
    match role {
        RackRole::Voice => theme.accent.routing,
        RackRole::Bus => theme.accent.modulation,
        RackRole::Return => theme.accent.warning_key,
        RackRole::Master => theme.accent.focus,
    }
}

/// Render a stereo `Bus`, `Return`, or `Master` Sound Rack inside the unified Sound Rack Lens.
pub(super) fn draw_bus_rack_deck(
    dl: &mut DisplayList,
    area: Rect,
    view: &RackLensView,
    bus: &BusRackView,
    focused: bool,
    _mode: UiModeKind,
    theme: &Theme,
) {
    if area.is_empty() {
        return;
    }

    let mut stack = VStack::new(area, 0.0);
    let bar_h = theme.scale_px(26.0).clamp(22.0, 34.0);
    let gap = theme.scale_px(6.0).max(4.0);

    // 1. Top Signal-Flow Header Strip (Role badge · Incoming Sources · Mute/Solo · Output).
    if stack.fits(bar_h + 44.0) {
        let bar = stack.take(bar_h);
        draw_bus_routing_bar(dl, bar, view, bus, theme);
        stack.spacer(gap);
    }

    // 2. Build bottom semantic control pods (`OUT STRIP`, `SENDS`, `SIDECHAIN DUCK`, `LINKS`).
    let mut pods: Vec<ControlPodView> = Vec::with_capacity(4);
    if !bus.out_controls.is_empty() {
        pods.push(ControlPodView {
            title: "OUT STRIP",
            controls: bus.out_controls.clone(),
        });
    }
    if !bus.send_controls.is_empty() {
        pods.push(ControlPodView {
            title: "SENDS",
            controls: bus.send_controls.clone(),
        });
    }
    if !bus.duck_controls.is_empty() {
        pods.push(ControlPodView {
            title: "SIDECHAIN DUCK",
            controls: bus.duck_controls.clone(),
        });
    }
    if !bus.link_controls.is_empty() && pods.len() < 3 {
        pods.push(ControlPodView {
            title: "MOD & MACROS",
            controls: bus.link_controls.clone(),
        });
    }

    let rem = stack.take_remaining();
    if rem.is_empty() {
        return;
    }
    let pods_h = semantic_pods_height(&pods, rem.w, rem.h, theme);
    let (stage_area, pods_area) = if !pods.is_empty() && pods_h > 0.0 && rem.h >= pods_h + 72.0 {
        let sh = (rem.h - pods_h - gap).max(60.0);
        (
            Rect::new(rem.x, rem.y, rem.w, sh),
            Some(Rect::new(rem.x, rem.y + sh + gap, rem.w, pods_h)),
        )
    } else {
        (rem, None)
    };

    // 3. Primary Middle Stage: Stereo FX Chain Bay (left) + Live Terminal OUT Meter Card (right).
    let show_meter_card = stage_area.w >= theme.scale_px(380.0);
    if show_meter_card {
        let meter_w = (stage_area.w * 0.24).clamp(theme.scale_px(124.0), theme.scale_px(210.0));
        let chain_w = (stage_area.w - meter_w - gap).max(160.0);
        let chain_rect = Rect::new(stage_area.x, stage_area.y, chain_w, stage_area.h);
        let meter_rect = Rect::new(
            chain_rect.right() + gap,
            stage_area.y,
            meter_w,
            stage_area.h,
        );
        draw_chain_stage_card(dl, chain_rect, view, theme);
        draw_out_meter_card(dl, meter_rect, view, bus, theme);
    } else {
        draw_chain_stage_card(dl, stage_area, view, theme);
    }

    // 4. Bottom Semantic Control Pods (rotary dials, switches, routing selector).
    if let Some(p_rect) = pods_area {
        draw_semantic_pods_row(dl, p_rect, &pods, ControlHitDomain::Rack, focused, theme);
    }
}

fn draw_bus_routing_bar(
    dl: &mut DisplayList,
    bar: Rect,
    view: &RackLensView,
    bus: &BusRackView,
    theme: &Theme,
) {
    if bar.is_empty() {
        return;
    }
    dl.with_clip(bar, |dl| {
        let font = theme.font.caption;
        let cw = theme.char_width(font).max(1.0);
        let pill_h = (bar.h - theme.scale_px(4.0)).clamp(16.0, 26.0);
        let pill_y = bar.y + (bar.h - pill_h) * 0.5;
        let gap = theme.scale_px(5.0).max(4.0);

        let role_col = role_accent(view.role, theme);
        let role_lbl = match view.role {
            RackRole::Bus => "BUS RACK",
            RackRole::Return => "RETURN RACK",
            RackRole::Master => "MASTER RACK",
            RackRole::Voice => "VOICE RACK",
        };
        let role_w = (role_lbl.chars().count() as f32 * cw + theme.scale_px(14.0))
            .clamp(theme.scale_px(64.0), theme.scale_px(126.0));
        let mut row = HStack::new(Rect::new(bar.x, pill_y, bar.w, pill_h), gap);

        let role_r = row.take_full(role_w.min(row.remaining()));
        let (rbg, rbdr, rfg) = theme.pill_colors(role_col, true);
        dl.panel(role_r, rbg, rbdr, theme.radii.badge, 1.1, 0.12);
        dl.text(role_r, role_lbl, font, true, rfg, TextAlign::Center);

        // Right-aligned status/output badges (`MUTED`, `SOLO`, `→ Master / DAC`).
        let mut right_reserve = 0.0_f32;
        let out_lbl = format!("→ {}", view.output_label);
        let out_w = (out_lbl.chars().count() as f32 * cw + theme.scale_px(14.0))
            .clamp(theme.scale_px(64.0), theme.scale_px(140.0));
        if row.remaining() > out_w + gap {
            right_reserve += out_w + gap;
            let out_r = Rect::new(bar.right() - out_w, pill_y, out_w, pill_h);
            dl.panel(
                out_r,
                theme.surface.recessed,
                theme.border.hairline,
                theme.radii.badge,
                1.0,
                0.0,
            );
            dl.text(
                out_r,
                trim_label(&out_lbl, ((out_r.w - 8.0) / cw).floor().max(4.0) as usize),
                font,
                false,
                theme.text.secondary,
                TextAlign::Center,
            );
        }
        if view.muted && row.remaining() > right_reserve + theme.scale_px(56.0) {
            let mw = theme.scale_px(50.0);
            let mr = Rect::new(bar.right() - right_reserve - mw, pill_y, mw, pill_h);
            let (mbg, mbdr, mfg) = theme.pill_colors(theme.accent.alert, false);
            dl.panel(mr, mbg, mbdr, theme.radii.badge, 1.0, 0.12);
            dl.text(mr, "MUTE", font, true, mfg, TextAlign::Center);
            right_reserve += mw + gap;
        }
        if view.solo && row.remaining() > right_reserve + theme.scale_px(56.0) {
            let sw = theme.scale_px(50.0);
            let sr = Rect::new(bar.right() - right_reserve - sw, pill_y, sw, pill_h);
            let (sbg, sbdr, sfg) = theme.pill_colors(theme.accent.warning_key, false);
            dl.panel(sr, sbg, sbdr, theme.radii.badge, 1.0, 0.12);
            dl.text(sr, "SOLO", font, true, sfg, TextAlign::Center);
            right_reserve += sw + gap;
        }

        // Incoming routed sources (`← Kick`, `← Snare`, ...).
        let sources_avail = (bar.right() - right_reserve - row.cursor_x()).max(0.0);
        if sources_avail < theme.scale_px(64.0) {
            return;
        }
        if bus.incoming_sources.is_empty() {
            let empty_lbl = match view.role {
                RackRole::Return => "No sends routed to this Return",
                RackRole::Master => "Final stereo sum",
                RackRole::Bus | RackRole::Voice => "No racks routed to this Bus",
            };
            let max_c = (sources_avail / cw).floor().max(4.0) as usize;
            dl.text(
                Rect::new(row.cursor_x(), pill_y, sources_avail, pill_h),
                trim_label(empty_lbl, max_c),
                font,
                false,
                theme.text.muted,
                TextAlign::Left,
            );
            return;
        }

        let mut used = 0.0_f32;
        let overflow_reserve = theme.scale_px(38.0);
        let mut shown = 0usize;
        for (idx, (src_name, src_role)) in bus.incoming_sources.iter().enumerate() {
            let lbl = format!("← {src_name}");
            let w = (lbl.chars().count() as f32 * cw + theme.scale_px(14.0))
                .clamp(theme.scale_px(52.0), theme.scale_px(136.0));
            let remaining_after = bus.incoming_sources.len().saturating_sub(idx + 1);
            let need = w + if remaining_after > 0 {
                overflow_reserve + gap
            } else {
                0.0
            };
            if used + need > sources_avail && shown > 0 {
                break;
            }
            let pr = row.take_full(w.min((sources_avail - used).max(0.0)));
            if pr.w < theme.scale_px(40.0) {
                break;
            }
            let scol = role_accent(*src_role, theme);
            dl.panel(
                pr,
                theme.surface.elevated,
                theme.border.hairline,
                theme.radii.badge,
                1.0,
                0.0,
            );
            dl.rounded(
                Rect::new(pr.x + 1.5, pr.y + 3.0, 2.0, (pr.h - 6.0).max(4.0)),
                theme.dimmed(scol, 0.80),
                1.0,
            );
            let max_c = ((pr.w - 10.0) / cw).floor().max(3.0) as usize;
            dl.text(
                pr.inset(5.0, 0.0),
                trim_label(&lbl, max_c),
                font,
                false,
                theme.text.secondary,
                TextAlign::Left,
            );
            used += pr.w + gap;
            shown += 1;
        }
        let hidden = bus.incoming_sources.len().saturating_sub(shown);
        if hidden > 0 && row.remaining() >= theme.scale_px(32.0) {
            let ov = row.take_full(theme.scale_px(34.0).min(row.remaining()));
            dl.panel(
                ov,
                theme.surface.recessed,
                theme.border.hairline,
                theme.radii.badge,
                1.0,
                0.0,
            );
            dl.text(
                ov,
                format!("+{hidden}"),
                font,
                true,
                theme.text.muted,
                TextAlign::Center,
            );
        }
    });
}

fn draw_chain_stage_card(dl: &mut DisplayList, area: Rect, view: &RackLensView, theme: &Theme) {
    let shell =
        CardShell::stage_glass(theme.radii.panel, theme.scale_px(10.0), theme.scale_px(8.0));
    let content = shell.draw(dl, area, theme);
    if content.is_empty() {
        return;
    }
    dl.with_clip(content, |dl| {
        let hdr_h = theme.scale_px(22.0).clamp(18.0, 28.0);
        let (hdr, body) = content.split_top(hdr_h);
        let font = theme.font.caption;
        let cw = theme.char_width(font).max(1.0);

        // Right-side clickable `[+ Add FX]` action pill.
        let add_lbl = "+ Add FX";
        let add_w = (add_lbl.chars().count() as f32 * cw + theme.scale_px(16.0))
            .clamp(theme.scale_px(64.0), theme.scale_px(108.0));
        let show_add = hdr.w >= add_w + theme.scale_px(90.0);
        let title_w = if show_add {
            (hdr.w - add_w - theme.scale_px(8.0)).max(40.0)
        } else {
            hdr.w
        };
        let count_lbl = if view.chain_effects.is_empty() {
            "STEREO FX CHAIN  ·  Clean".to_string()
        } else {
            format!(
                "STEREO FX CHAIN  ·  {} device{}",
                view.chain_effects.len(),
                if view.chain_effects.len() == 1 {
                    ""
                } else {
                    "s"
                }
            )
        };
        let max_t = (title_w / cw).floor().max(6.0) as usize;
        dl.text(
            Rect::new(hdr.x, hdr.y, title_w, hdr.h),
            trim_label(&count_lbl, max_t),
            font,
            true,
            theme.text.secondary,
            TextAlign::Left,
        );
        if show_add {
            let add_r = Rect::new(
                hdr.right() - add_w,
                hdr.y + 1.0,
                add_w,
                (hdr.h - 2.0).max(14.0),
            );
            let (abg, abdr, afg) = theme.pill_colors(theme.accent.focus, false);
            dl.panel(add_r, abg, abdr, theme.radii.badge, 1.0, 0.08);
            dl.text(add_r, add_lbl, font, true, afg, TextAlign::Center);
            dl.push_hit_rect(add_r, HitTarget::Rack(RackHit::AddChainEffect));
        }

        let body = Rect::new(
            body.x,
            body.y + theme.scale_px(6.0),
            body.w,
            (body.h - theme.scale_px(6.0)).max(0.0),
        );
        if body.h < theme.scale_px(32.0) || body.w < theme.scale_px(80.0) {
            return;
        }

        if view.chain_effects.is_empty() {
            draw_empty_chain_prompt(dl, body, view.role, theme);
            return;
        }

        draw_fx_chain_cards(dl, body, &view.chain_effects, theme);
    });
}

fn draw_empty_chain_prompt(dl: &mut DisplayList, body: Rect, role: RackRole, theme: &Theme) {
    let box_w = body.w.min(theme.scale_px(360.0));
    let box_h = body.h.min(theme.scale_px(88.0)).max(theme.scale_px(48.0));
    let r = Rect::new(
        body.x + (body.w - box_w) * 0.5,
        body.y + (body.h - box_h) * 0.5,
        box_w,
        box_h,
    );
    dl.quad_full(
        r,
        QuadStyle::solid(theme.surface.recessed)
            .with_radius(theme.radii.panel)
            .with_border(theme.border.hairline, 1.0),
    );
    let inner = r.inset(theme.scale_px(10.0), theme.scale_px(8.0));
    let (msg_r, btn_r) = inner.split_top((inner.h * 0.52).max(16.0));
    let hint = match role {
        RackRole::Return => "Add Reverb, Delay, or Chorus for parallel send processing",
        RackRole::Master => "Clean 32-bit float Master bus · add EQ, Comp, or Limiter",
        RackRole::Bus | RackRole::Voice => {
            "Signal flows straight to Out strip · click to insert FX"
        }
    };
    let cw = theme.char_width(theme.font.small).max(1.0);
    dl.text(
        msg_r,
        trim_label(hint, (msg_r.w / cw).floor().max(8.0) as usize),
        theme.font.small,
        false,
        theme.text.muted,
        TextAlign::Center,
    );
    if btn_r.h >= theme.scale_px(18.0) {
        let bw = theme.scale_px(148.0).min(btn_r.w);
        let bh = theme.scale_px(22.0).min(btn_r.h);
        let br = Rect::new(
            btn_r.x + (btn_r.w - bw) * 0.5,
            btn_r.y + (btn_r.h - bh) * 0.5,
            bw,
            bh,
        );
        let (bg, bdr, fg) = theme.pill_colors(theme.accent.focus, false);
        dl.panel(br, bg, bdr, theme.radii.badge, 1.0, 0.08);
        dl.text(
            br,
            "+ Add Stereo Effect",
            theme.font.caption,
            true,
            fg,
            TextAlign::Center,
        );
        dl.push_hit_rect(br, HitTarget::Rack(RackHit::AddChainEffect));
    }
}

fn draw_fx_chain_cards(
    dl: &mut DisplayList,
    body: Rect,
    chain: &[RackInsertCardView],
    theme: &Theme,
) {
    let arrow_w = theme.scale_px(14.0).clamp(10.0, 20.0);
    let n = chain.len();
    let max_card_w = theme.scale_px(176.0);
    let min_card_w = theme.scale_px(76.0);
    let overflow_w = theme.scale_px(38.0);
    // Compute how many cards fit cleanly without clipping or leaving an orphaned trailing arrow.
    let mut visible = n;
    while visible > 1 {
        let reserve_overflow = if visible < n {
            arrow_w + overflow_w
        } else {
            0.0
        };
        let need = visible as f32 * min_card_w
            + visible.saturating_sub(1) as f32 * arrow_w
            + reserve_overflow;
        if need <= body.w {
            break;
        }
        visible -= 1;
    }
    let hidden = n.saturating_sub(visible);
    let vis_arrows = visible.saturating_sub(1) as f32 * arrow_w;
    let overflow_slot = if hidden > 0 {
        arrow_w + overflow_w
    } else {
        0.0
    };
    let avail_for_cards = (body.w - vis_arrows - overflow_slot).max(theme.scale_px(56.0));
    let card_w = (avail_for_cards / visible.max(1) as f32).clamp(theme.scale_px(56.0), max_card_w);
    let card_h = body.h.clamp(theme.scale_px(56.0), theme.scale_px(124.0));
    let card_y = body.y + (body.h - card_h) * 0.5;
    let total_w = card_w * visible as f32 + vis_arrows + overflow_slot;
    let start_x = if total_w < body.w {
        body.x + (body.w - total_w) * 0.5
    } else {
        body.x
    };

    let mut x = start_x;
    for (idx, fx) in chain.iter().take(visible).enumerate() {
        let w = card_w.min((body.right() - x).max(0.0));
        if w < theme.scale_px(36.0) {
            break;
        }
        let cr = Rect::new(x, card_y, w, card_h);
        let accent = if fx.bypassed {
            theme.badges.bypass
        } else {
            theme.accent.modulation
        };
        dl.quad_full(
            cr,
            QuadStyle::gradient(theme.surface.elevated, theme.surface.recessed)
                .with_radius(theme.radii.panel)
                .with_border(
                    if fx.bypassed {
                        theme.border.hairline
                    } else {
                        theme.subtle_border(accent)
                    },
                    1.0,
                ),
        );
        draw_glass_top_sheen(dl, cr, theme.radii.panel, theme.glass.highlight);
        // Left vertical accent stripe matching Design System chips/cards.
        dl.rounded(
            Rect::new(cr.x + 2.0, cr.y + 5.0, 2.5, (cr.h - 10.0).max(8.0)),
            theme.dimmed(accent, if fx.bypassed { 0.45 } else { 0.90 }),
            1.25,
        );

        let inner = cr.inset(theme.scale_px(8.0), theme.scale_px(6.0));
        if !inner.is_empty() {
            let (top, rest) = inner.split_top(theme.scale_px(16.0).min(inner.h * 0.35));
            let (mid, bot) = rest.split_bottom(theme.scale_px(16.0).min(rest.h * 0.45));
            let slot_tag = format!("FX {}  ·  {}", idx + 1, fx.kind_badge);
            let cap_cw = theme.char_width(theme.font.caption).max(1.0);
            dl.text(
                top,
                trim_label(&slot_tag, (top.w / cap_cw).floor().max(4.0) as usize),
                theme.font.caption,
                true,
                accent,
                TextAlign::Left,
            );

            let name_cw = theme.char_width(theme.font.small).max(1.0);
            dl.text(
                mid,
                trim_label(&fx.name, (mid.w / name_cw).floor().max(4.0) as usize),
                theme.font.small,
                !fx.bypassed,
                if fx.bypassed {
                    theme.text.muted
                } else {
                    theme.text.primary
                },
                TextAlign::Left,
            );

            let (status_lbl, status_col) = if fx.bypassed {
                ("BYPASSED".to_string(), theme.text.muted)
            } else if fx.gr_db > 0.1 {
                (format!("GR -{:.1} dB", fx.gr_db), theme.accent.warning_key)
            } else {
                ("ACTIVE · Click to edit".to_string(), theme.text.secondary)
            };
            dl.text(
                bot,
                trim_label(&status_lbl, (bot.w / cap_cw).floor().max(4.0) as usize),
                theme.font.caption,
                fx.gr_db > 0.1 && !fx.bypassed,
                status_col,
                TextAlign::Left,
            );
        }
        dl.push_hit_rect(cr, HitTarget::Rack(RackHit::ChainEffect(fx.device_id)));
        x += w;

        let draw_next_arrow = idx + 1 < visible || hidden > 0;
        if draw_next_arrow && x + arrow_w <= body.right() {
            dl.text(
                Rect::new(x, card_y, arrow_w, card_h),
                "→",
                theme.font.small,
                true,
                theme.text.muted,
                TextAlign::Center,
            );
            x += arrow_w;
        }
    }

    if hidden > 0 && x + theme.scale_px(24.0) <= body.right() {
        let badge_w = overflow_w.min((body.right() - x).max(0.0));
        let badge_h = theme.scale_px(24.0).min(card_h);
        let br = Rect::new(x, card_y + (card_h - badge_h) * 0.5, badge_w, badge_h);
        let (bg, bdr, fg) = theme.pill_colors(theme.accent.modulation, false);
        dl.panel(br, bg, bdr, theme.radii.badge, 1.0, 0.0);
        dl.text(
            br,
            format!("+{hidden}"),
            theme.font.caption,
            true,
            fg,
            TextAlign::Center,
        );
    }
}

fn draw_out_meter_card(
    dl: &mut DisplayList,
    area: Rect,
    view: &RackLensView,
    bus: &BusRackView,
    theme: &Theme,
) {
    let shell = CardShell::stage_glass(theme.radii.panel, theme.scale_px(8.0), theme.scale_px(8.0));
    let content = shell.draw(dl, area, theme);
    if content.is_empty() {
        return;
    }
    dl.with_clip(content, |dl| {
        let hdr_h = theme.scale_px(18.0).clamp(15.0, 24.0);
        let (hdr, rest) = content.split_top(hdr_h);
        let is_master = view.role.is_master();
        let clipped = bus.meter.is_some_and(|m| m.clipped);
        let hot = bus.meter.is_some_and(|m| m.hot && !m.clipped);

        let (hdr_lbl, hdr_col) = if clipped {
            ("OUT  ·  !CLIP", theme.meter.clip)
        } else if hot {
            ("OUT  ·  HOT", theme.meter.hot)
        } else {
            ("OUT METER", theme.text.secondary)
        };
        dl.text(
            hdr,
            hdr_lbl,
            theme.font.caption,
            true,
            hdr_col,
            TextAlign::Center,
        );

        let meter_body = Rect::new(
            rest.x,
            rest.y + theme.scale_px(4.0),
            rest.w,
            (rest.h - theme.scale_px(4.0)).max(0.0),
        );
        if meter_body.h < theme.scale_px(28.0) {
            return;
        }

        let norms = bus.meter_norms.unwrap_or_default();
        let show_gr = bus.gr_tag.is_some() && meter_body.w >= theme.scale_px(64.0);
        let gr_w = if show_gr { theme.scale_px(14.0) } else { 0.0 };
        let gap = theme.scale_px(6.0);
        let meter_w = (meter_body.w - gr_w - if show_gr { gap } else { 0.0 })
            .clamp(theme.scale_px(22.0), theme.scale_px(56.0));
        let total_w = meter_w + if show_gr { gap + gr_w } else { 0.0 };
        let sx = meter_body.x + ((meter_body.w - total_w) * 0.5).max(0.0);

        let foot_h = theme.scale_px(16.0);
        let (bars_r, foot_r) = if meter_body.h >= foot_h + theme.scale_px(28.0) {
            let (b, f) = meter_body.split_bottom(foot_h);
            (Rect::new(b.x, b.y, b.w, (b.h - 3.0).max(16.0)), Some(f))
        } else {
            (meter_body, None)
        };

        let mut stereo = StereoMeter::from_norms(norms)
            .hot(hot)
            .clipped(clipped)
            .is_master(is_master)
            .orientation(MeterOrientation::Vertical)
            .observed(bus.observed);
        if let Some(m) = bus.meter.filter(|m| m.stereo_correlation.is_finite()) {
            stereo = stereo.correlation(m.stereo_correlation);
        }
        stereo.draw(dl, Rect::new(sx, bars_r.y, meter_w, bars_r.h), theme);

        if show_gr {
            GrMeter::new(bus.gr_db, bus.gr_hold_db)
                .orientation(MeterOrientation::Vertical)
                .show_readout(false)
                .draw(
                    dl,
                    Rect::new(sx + meter_w + gap, bars_r.y, gr_w, bars_r.h),
                    theme,
                );
        }

        if let Some(fr) = foot_r {
            dl.text(
                fr,
                &bus.peak_db_label,
                theme.font.caption,
                clipped || hot,
                if clipped {
                    theme.meter.clip
                } else if hot {
                    theme.meter.hot
                } else {
                    theme.text.muted
                },
                TextAlign::Center,
            );
        }
    });
}
