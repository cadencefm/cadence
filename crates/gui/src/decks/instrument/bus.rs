//! Unified Stereo Sound Rack visual stage (`Overview`, inline `Effect`, inline `Modulator`, `Out`).
//!
//! Renders Bus, Return, and Master Sound Racks with the same unified strip grammar and tall live
//! visual DSP cards as Voice Racks, and exports shared inline `Effect` and rack-level `Lfo`/`Env`
//! modulator stages reused by Voice Racks as well.
//!
//! Strict Design System compliance (`docs/spec/design-system.md`):
//! - Zero hardcoded RGBA outside `theme.rs`
//! - Zero arithmetic on `FontTokens`
//! - Quiet neutral `theme.border.hairline` resting borders + semantic left accent stripe
//! - Proportional `theme.scale_px(...)` geometry (`85%`–`150%` `ui_scale`)
//! - Balanced scissor clips via `DisplayList::with_clip`
use super::cards::{draw_semantic_pods_row, semantic_pods_height};
use super::visuals::{draw_module_visual, draw_quick_card_plot};
use crate::decks::effect::{draw_effect_body, draw_effect_visual_only, EffectPresentation};
use crate::display::{trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitTarget, RackHit};
use crate::theme::{Color, Theme};
use crate::widgets::param_pill_strip::ControlHitDomain;
use crate::widgets::primitives::draw_glass_top_sheen;
use crate::widgets::studio::{GrMeter, MeterOrientation, Oscilloscope, StereoMeter};
use crate::widgets::{draw_pod_control_grid, param_pill_strip_height, CardShell, HStack, VStack};
use cadence_app::view::{
    BusRackView, ControlPodView, ControlView, OutParam, ParamRef, RackChainFocus,
    RackInsertCardView, RackLensView, RackModCardView, RackRole, UiModeKind,
};

fn role_accent(role: RackRole, theme: &Theme) -> Color {
    match role {
        RackRole::Voice => theme.accent.routing,
        RackRole::Bus => theme.accent.modulation,
        RackRole::Return => theme.accent.warning_key,
        RackRole::Master => theme.accent.focus,
    }
}

fn modulator_accent(is_lfo: bool, bypassed: bool, theme: &Theme) -> Color {
    if bypassed {
        theme.badges.bypass
    } else if is_lfo {
        theme.accent.modulation
    } else {
        theme.accent.playhead
    }
}

fn effect_accent(bypassed: bool, theme: &Theme) -> Color {
    if bypassed {
        theme.badges.bypass
    } else {
        theme.accent.focus
    }
}

/// Render a stereo `Bus`, `Return`, or `Master` Sound Rack inside the unified Sound Rack Lens.
pub(super) fn draw_bus_rack_deck(
    dl: &mut DisplayList,
    area: Rect,
    view: &RackLensView,
    bus: &BusRackView,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    if area.is_empty() {
        return;
    }

    let mut stack = VStack::new(area, 0.0);
    let bar_h = theme.scale_px(26.0);
    let gap = theme.scale_px(6.0).max(4.0);

    // 1. Unified Chip Strip (`[CHAIN]` | `[LFO/ENV]` `[+ Mod]` | `[FX1..]` `[+ FX]` | `[OUT]`).
    if stack.fits(bar_h + theme.scale_px(48.0)) {
        let bar = stack.take(bar_h);
        draw_bus_chip_strip(dl, bar, view, bus, theme);
        stack.spacer(gap);
    }

    let stage = stack.take_remaining();
    if stage.is_empty() {
        return;
    }

    // 2. Dispatch active stereo-chain focus stage in-place inside the Sound Rack Lens.
    if let Some(fx_view) = view.focused_effect.as_deref() {
        draw_inline_effect_stage(dl, stage, view, fx_view, focused, mode, theme);
        return;
    }
    if let Some(mod_card) = view.focused_modulator.as_deref() {
        draw_inline_modulator_stage(dl, stage, view, mod_card, focused, theme);
        return;
    }
    if view.chain_focus == RackChainFocus::Out {
        draw_bus_out_stage(dl, stage, view, bus, focused, theme);
        return;
    }

    draw_bus_overview_stage(dl, stage, view, bus, focused, theme);
}

/// Draw a quiet-bordered chip pill matching Voice Rack module strip visual grammar.
#[allow(clippy::too_many_arguments)]
fn draw_strip_chip(
    dl: &mut DisplayList,
    rect: Rect,
    tag: Option<&str>,
    label: &str,
    accent: Color,
    active: bool,
    bypassed: bool,
    hit: HitTarget,
    theme: &Theme,
) {
    if rect.w < theme.scale_px(22.0) || rect.h < theme.scale_px(12.0) {
        return;
    }
    let font = theme.font.caption;
    let cw = theme.char_width(font).max(1.0);
    if active {
        let (bg, border, _) = theme.pill_colors(accent, true);
        dl.panel(
            rect,
            bg,
            border,
            theme.radii.badge,
            theme.stroke.focus,
            if bypassed {
                theme.glow.none
            } else {
                theme.glow.active
            },
        );
    } else {
        dl.panel(
            rect,
            theme.surface.elevated,
            theme.border.hairline,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.none,
        );
        dl.rounded(
            Rect::new(rect.x + 1.5, rect.y + 3.0, 2.0, (rect.h - 6.0).max(4.0)),
            theme.dimmed(
                accent,
                if bypassed {
                    theme.opacity.ghost
                } else {
                    theme.opacity.prominent
                },
            ),
            1.0,
        );
    }

    if let Some(tag_text) = tag {
        let tag_w = (tag_text.chars().count() as f32 * cw + theme.scale_px(6.0)).min(rect.w * 0.44);
        let tag_rect = Rect::new(
            rect.x + theme.scale_px(5.0),
            rect.y + 2.0,
            tag_w,
            (rect.h - 4.0).max(10.0),
        );
        if active {
            dl.rounded(
                tag_rect,
                theme.translucent_tint(accent, 0.85),
                theme.radii.badge,
            );
        }
        dl.text(
            tag_rect,
            tag_text,
            font,
            true,
            if active {
                theme.focus_ring(accent)
            } else {
                theme.dimmed(
                    accent,
                    if bypassed {
                        theme.opacity.secondary
                    } else {
                        theme.opacity.strong
                    },
                )
            },
            TextAlign::Center,
        );
        let lbl_x = tag_rect.right() + theme.scale_px(4.0);
        let reserve = if matches!(hit, HitTarget::Rack(RackHit::ModulatorPill(_))) {
            crate::widgets::primitives::modulation_jack(dl, rect, theme)
        } else {
            0.0
        };
        let lbl_w = (rect.right() - lbl_x - theme.scale_px(4.0) - reserve).max(0.0);
        if lbl_w >= cw * 2.0 {
            let max_c = (lbl_w / cw).floor().max(1.0) as usize;
            dl.text(
                Rect::new(lbl_x, rect.y, lbl_w, rect.h),
                trim_label(label, max_c),
                font,
                active && !bypassed,
                if bypassed {
                    theme.text.muted
                } else if active {
                    theme.text.primary
                } else {
                    theme.text.secondary
                },
                TextAlign::Left,
            );
        }
    } else {
        let max_c = ((rect.w - theme.scale_px(8.0)) / cw).floor().max(2.0) as usize;
        dl.text(
            rect.inset(theme.scale_px(4.0), 0.0),
            trim_label(label, max_c),
            font,
            active || !bypassed,
            if bypassed {
                theme.text.muted
            } else if active {
                theme.text.primary
            } else {
                accent
            },
            TextAlign::Center,
        );
    }

    dl.push_hit_rect(rect, hit);
}

fn chip_width(tag: Option<&str>, label: &str, theme: &Theme) -> f32 {
    let cw = theme.char_width(theme.font.caption).max(1.0);
    let tag_w = tag.map_or(0.0, |t| {
        t.chars().count() as f32 * cw + theme.scale_px(10.0)
    });
    let lbl_w = label.chars().count() as f32 * cw;
    (tag_w + lbl_w + theme.scale_px(16.0)).clamp(theme.scale_px(48.0), theme.scale_px(148.0))
}

fn action_chip_width(label: &str, theme: &Theme) -> f32 {
    let cw = theme.char_width(theme.font.caption).max(1.0);
    (label.chars().count() as f32 * cw + theme.scale_px(14.0))
        .clamp(theme.scale_px(46.0), theme.scale_px(92.0))
}

/// Draw inline rack modulator chips (`[LFO]`, `[ENV]`, `[+ Mod]`) and stereo FX chain chips
/// (`[FX1 EQ]`, `[+ FX]`) into an existing horizontal strip (`HStack`), shared between Voice
/// Racks and Bus / Return / Master Racks.
pub(super) fn draw_chain_inline_chips(
    dl: &mut DisplayList,
    strip: &mut HStack,
    view: &RackLensView,
    theme: &Theme,
) {
    let min_chip = theme.scale_px(40.0);

    // Rack-level modulators (`LFO` / `ENV`) + `[+ Mod]`.
    for m in &view.chain_modulators {
        let tag = if m.bypassed { "BYP" } else { m.tag };
        let w = chip_width(Some(tag), &m.name, theme).min(strip.remaining());
        if w < min_chip {
            return;
        }
        let r = strip.take_full(w);
        draw_strip_chip(
            dl,
            r,
            Some(tag),
            &m.name,
            modulator_accent(m.is_lfo, m.bypassed, theme),
            m.active,
            m.bypassed,
            HitTarget::Rack(RackHit::ModulatorPill(m.mod_id)),
            theme,
        );
    }
    let add_mod_w = action_chip_width("+ Mod", theme);
    if strip.remaining() >= add_mod_w {
        let r = strip.take_full(add_mod_w);
        draw_strip_chip(
            dl,
            r,
            None,
            "+ Mod",
            theme.accent.modulation,
            false,
            false,
            HitTarget::Rack(RackHit::AddModulator),
            theme,
        );
    }

    // Subtle divider before stereo FX chain chips when space permits.
    if strip.remaining() >= min_chip + theme.scale_px(12.0) {
        let div = strip.take_full(theme.scale_px(6.0));
        dl.fill(
            Rect::new(
                div.x + div.w * 0.5 - 0.5,
                div.y + theme.scale_px(3.0),
                1.0,
                (div.h - theme.scale_px(6.0)).max(6.0),
            ),
            theme.border.hairline,
        );
    }

    // Stereo FX chain chips + `[+ FX]`.
    for (idx, fx) in view.chain_effects.iter().enumerate() {
        let tag = if fx.bypassed {
            "BYP".to_string()
        } else {
            format!("FX{}", idx + 1)
        };
        let w = chip_width(Some(&tag), &fx.name, theme).min(strip.remaining());
        if w < min_chip {
            return;
        }
        let r = strip.take_full(w);
        draw_strip_chip(
            dl,
            r,
            Some(&tag),
            &fx.name,
            effect_accent(fx.bypassed, theme),
            fx.active,
            fx.bypassed,
            HitTarget::Rack(RackHit::ChainEffect(fx.device_id)),
            theme,
        );
    }
    let add_fx_w = action_chip_width("+ FX", theme);
    if strip.remaining() >= add_fx_w {
        let r = strip.take_full(add_fx_w);
        draw_strip_chip(
            dl,
            r,
            None,
            "+ FX",
            theme.accent.focus,
            false,
            false,
            HitTarget::Rack(RackHit::AddChainEffect),
            theme,
        );
    }
}

fn draw_bus_chip_strip(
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
        let pill_h = (bar.h - theme.scale_px(4.0)).clamp(17.0, 26.0);
        let pill_y = bar.y + (bar.h - pill_h) * 0.5;
        let gap = theme.scale_px(5.0).max(4.0);

        // Right-aligned `[OUT]` stage chip (plus `MUTE` / `SOLO` status pills if active).
        let mut right_used = 0.0_f32;
        let out_w = chip_width(Some("OUT"), "Strip", theme);
        let out_rect = if bar.w >= out_w + theme.scale_px(96.0) {
            right_used += out_w + gap;
            Some(Rect::new(bar.right() - out_w, pill_y, out_w, pill_h))
        } else {
            None
        };
        if let Some(or) = out_rect {
            draw_strip_chip(
                dl,
                or,
                Some("OUT"),
                "Strip",
                role_accent(view.role, theme),
                view.chain_focus == RackChainFocus::Out,
                view.muted,
                HitTarget::Rack(RackHit::ChainOut),
                theme,
            );
        }
        if view.muted && bar.w > right_used + theme.scale_px(120.0) {
            let mw = action_chip_width("MUTE", theme);
            let mr = Rect::new(bar.right() - right_used - mw, pill_y, mw, pill_h);
            let (mbg, mbdr, mfg) = theme.pill_colors(theme.accent.alert, false);
            dl.panel(
                mr,
                mbg,
                mbdr,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.subtle,
            );
            dl.text(mr, "MUTE", theme.font.caption, true, mfg, TextAlign::Center);
            right_used += mw + gap;
        }
        if view.solo && bar.w > right_used + theme.scale_px(120.0) {
            let sw = action_chip_width("SOLO", theme);
            let sr = Rect::new(bar.right() - right_used - sw, pill_y, sw, pill_h);
            let (sbg, sbdr, sfg) = theme.pill_colors(theme.accent.warning_key, false);
            dl.panel(
                sr,
                sbg,
                sbdr,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.subtle,
            );
            dl.text(sr, "SOLO", theme.font.caption, true, sfg, TextAlign::Center);
            right_used += sw + gap;
        }

        let left_w = (bar.w - right_used).max(0.0);
        let mut strip = HStack::new(Rect::new(bar.x, pill_y, left_w, pill_h), gap);

        // 1. `[CHAIN Overview]` pill (mirroring Voice Rack's `[PINS Quick]` pill).
        let ov_w = chip_width(Some("CHAIN"), "Overview", theme).min(strip.remaining());
        if ov_w >= theme.scale_px(44.0) {
            let ov_r = strip.take_full(ov_w);
            draw_strip_chip(
                dl,
                ov_r,
                Some("CHAIN"),
                "Overview",
                theme.accent.warning_key,
                view.chain_focus == RackChainFocus::Overview,
                false,
                HitTarget::Rack(RackHit::ChainOverview),
                theme,
            );
        }

        // 2. Unified inline rack modulators (`LFO`/`ENV` + `+ Mod`) and stereo FX (`FX1..` + `+ FX`).
        draw_chain_inline_chips(dl, &mut strip, view, theme);

        // 3. Subtle incoming-source count tag if spare width remains on the strip.
        if !bus.incoming_sources.is_empty() && strip.remaining() >= theme.scale_px(76.0) {
            let src_lbl = if bus.incoming_sources.len() == 1 {
                format!("← {}", bus.incoming_sources[0].0)
            } else {
                format!("← {} sources", bus.incoming_sources.len())
            };
            let sw = action_chip_width(&src_lbl, theme).min(strip.remaining());
            let sr = strip.take_full(sw);
            let cw = theme.char_width(theme.font.caption).max(1.0);
            dl.text(
                sr,
                trim_label(&src_lbl, (sr.w / cw).floor().max(4.0) as usize),
                theme.font.caption,
                false,
                theme.text.muted,
                TextAlign::Left,
            );
        }
    });
}

/// Overview stage for Bus, Return, and Master Racks:
/// Full-height side-by-side live visual cards (Rack Modulators + Stereo FX with live curves and
/// primary draggable dials) beside a slim terminal `OUT` meter & Gain/Pan strip card.
fn draw_bus_overview_stage(
    dl: &mut DisplayList,
    area: Rect,
    view: &RackLensView,
    bus: &BusRackView,
    focused: bool,
    theme: &Theme,
) {
    let gap = theme.scale_px(6.0).max(4.0);
    let show_out_card = area.w >= theme.scale_px(320.0);
    let (cards_area, out_area) = if show_out_card {
        let out_w = (area.w * 0.18).clamp(theme.scale_px(116.0), theme.scale_px(164.0));
        let left_w = (area.w - out_w - gap).max(theme.scale_px(160.0));
        (
            Rect::new(area.x, area.y, left_w, area.h),
            Some(Rect::new(area.x + left_w + gap, area.y, out_w, area.h)),
        )
    } else {
        (area, None)
    };

    let total_cards = view.chain_modulators.len() + view.chain_effects.len();
    if total_cards == 0 {
        draw_empty_bus_stage(dl, cards_area, view.role, theme);
    } else {
        draw_live_chain_cards(
            dl,
            cards_area,
            &view.chain_modulators,
            &view.chain_effects,
            focused,
            theme,
        );
    }

    if let Some(or) = out_area {
        draw_compact_out_strip_card(dl, or, view, bus, focused, theme);
    }
}

fn draw_empty_bus_stage(dl: &mut DisplayList, body: Rect, role: RackRole, theme: &Theme) {
    let shell = CardShell::stage_glass(
        theme.radii.panel,
        theme.scale_px(12.0),
        theme.scale_px(10.0),
    );
    let inner = shell.draw(dl, body, theme);
    if inner.is_empty() {
        return;
    }
    dl.with_clip(inner, |dl| {
        let box_w = inner.w.min(theme.scale_px(420.0));
        let box_h = inner.h.min(theme.scale_px(108.0)).max(theme.scale_px(64.0));
        let r = Rect::new(
            inner.x + (inner.w - box_w) * 0.5,
            inner.y + (inner.h - box_h) * 0.5,
            box_w,
            box_h,
        );
        dl.quad_full(
            r,
            QuadStyle::solid(theme.surface.recessed)
                .with_radius(theme.radii.panel)
                .with_border(theme.border.hairline, theme.stroke.hairline),
        );
        let pad = r.inset(theme.scale_px(12.0), theme.scale_px(10.0));
        let (msg_r, btn_r) = pad.split_top((pad.h * 0.50).max(18.0));
        let hint = match role {
            RackRole::Return => {
                "Parallel Return bus · add Reverb/Delay/Chorus or an LFO/Env modulator"
            }
            RackRole::Master => {
                "Clean 32-bit float Master bus · add EQ, Compressor, Limiter, or Modulators"
            }
            RackRole::Bus | RackRole::Voice => {
                "Stereo signal flows straight to Out · add Effects or LFO/Env Modulators"
            }
        };
        let cw = theme.char_width(theme.font.small).max(1.0);
        dl.text(
            msg_r,
            trim_label(hint, (msg_r.w / cw).floor().max(10.0) as usize),
            theme.font.small,
            false,
            theme.text.muted,
            TextAlign::Center,
        );
        if btn_r.h >= theme.scale_px(20.0) {
            let gap = theme.scale_px(8.0);
            let bw = ((btn_r.w - gap) * 0.5).clamp(theme.scale_px(100.0), theme.scale_px(164.0));
            let bh = theme.scale_px(24.0).min(btn_r.h);
            let total_w = bw * 2.0 + gap;
            let sx = btn_r.x + ((btn_r.w - total_w) * 0.5).max(0.0);
            let by = btn_r.y + (btn_r.h - bh) * 0.5;

            let fx_btn = Rect::new(sx, by, bw.min(btn_r.w), bh);
            let (bg1, bdr1, fg1) = theme.pill_colors(theme.accent.focus, false);
            dl.panel(
                fx_btn,
                bg1,
                bdr1,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.subtle,
            );
            dl.text(
                fx_btn,
                "+ Add Stereo Effect",
                theme.font.caption,
                true,
                fg1,
                TextAlign::Center,
            );
            dl.push_hit_rect(fx_btn, HitTarget::Rack(RackHit::AddChainEffect));

            if sx + bw + gap + theme.scale_px(70.0) <= btn_r.right() + 1.0 {
                let mod_btn = Rect::new(
                    sx + bw + gap,
                    by,
                    bw.min((btn_r.right() - (sx + bw + gap)).max(0.0)),
                    bh,
                );
                let (bg2, bdr2, fg2) = theme.pill_colors(theme.accent.modulation, false);
                dl.panel(
                    mod_btn,
                    bg2,
                    bdr2,
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.subtle,
                );
                dl.text(
                    mod_btn,
                    "+ Add Modulator",
                    theme.font.caption,
                    true,
                    fg2,
                    TextAlign::Center,
                );
                dl.push_hit_rect(mod_btn, HitTarget::Rack(RackHit::AddModulator));
            }
        }
    });
}

enum OverviewCard<'a> {
    Mod(&'a RackModCardView),
    Fx(usize, &'a RackInsertCardView),
}

fn draw_live_chain_cards(
    dl: &mut DisplayList,
    area: Rect,
    modulators: &[RackModCardView],
    effects: &[RackInsertCardView],
    focused: bool,
    theme: &Theme,
) {
    if area.is_empty() {
        return;
    }
    let mut cards: Vec<OverviewCard<'_>> = Vec::with_capacity(modulators.len() + effects.len());
    for m in modulators {
        cards.push(OverviewCard::Mod(m));
    }
    for (idx, fx) in effects.iter().enumerate() {
        cards.push(OverviewCard::Fx(idx, fx));
    }
    if cards.is_empty() {
        return;
    }

    dl.with_clip(area, |dl| {
        let gap = theme.scale_px(6.0).max(4.0);
        let min_card_w = theme.scale_px(156.0);
        let max_visible = ((area.w + gap) / (min_card_w + gap)).floor().max(1.0) as usize;
        let visible = cards.len().min(max_visible);
        let total_gaps = gap * visible.saturating_sub(1) as f32;
        let card_w = ((area.w - total_gaps) / visible as f32).max(theme.scale_px(120.0));

        for (i, card) in cards.iter().take(visible).enumerate() {
            let x = area.x + i as f32 * (card_w + gap);
            let w = if i + 1 == visible {
                (area.right() - x).max(0.0)
            } else {
                card_w
            };
            let rect = Rect::new(x, area.y, w, area.h);
            match card {
                OverviewCard::Mod(m) => draw_tall_modulator_card(dl, rect, m, focused, theme),
                OverviewCard::Fx(slot_idx, fx) => {
                    draw_tall_effect_card(dl, rect, *slot_idx, fx, focused, theme);
                }
            }
        }
    });
}

/// Draw one tall live Rack Modulator (`Lfo` or `Env`) card filling the full vertical stage height.
fn draw_tall_modulator_card(
    dl: &mut DisplayList,
    rect: Rect,
    m: &RackModCardView,
    focused: bool,
    theme: &Theme,
) {
    let accent = modulator_accent(m.is_lfo, m.bypassed, theme);
    dl.quad_full(
        rect,
        QuadStyle::gradient(theme.surface.elevated, theme.surface.recessed)
            .with_radius(theme.radii.panel)
            .with_border(theme.border.hairline, theme.stroke.hairline),
    );
    draw_glass_top_sheen(dl, rect, theme.radii.panel, theme.glass.highlight);
    dl.rounded(
        Rect::new(rect.x + 1.5, rect.y + 6.0, 2.5, (rect.h - 12.0).max(8.0)),
        theme.dimmed(
            accent,
            if m.bypassed {
                theme.opacity.muted
            } else {
                theme.opacity.strong
            },
        ),
        1.25,
    );

    let inner = rect.inset(theme.scale_px(7.0), theme.scale_px(6.0));
    if inner.is_empty() {
        return;
    }

    dl.with_clip(inner, |dl| {
        let hdr_h = theme.scale_px(22.0);
        let (hdr, rest) = inner.split_top(hdr_h);
        draw_tall_card_header(
            dl,
            hdr,
            m.tag,
            &m.name,
            None,
            accent,
            m.bypassed,
            HitTarget::Rack(RackHit::ModulatorPill(m.mod_id)),
            HitTarget::Rack(RackHit::ModulatorBypass(m.mod_id)),
            theme,
        );

        let gap = theme.scale_px(4.0);
        let body = Rect::new(rest.x, rest.y + gap, rest.w, (rest.h - gap).max(0.0));
        if body.h < theme.scale_px(32.0) {
            return;
        }

        // Bottom rotary hero dials (`ControlHitDomain::RackParam`).
        let dials_h = if !m.hero_controls.is_empty() && body.h >= theme.scale_px(96.0) {
            (param_pill_strip_height(theme) + theme.scale_px(8.0)).min(body.h * 0.36)
        } else {
            0.0
        };
        let (upper, dials_rect) = if dials_h > 0.0 {
            let (u, d) = body.split_bottom(dials_h);
            (Rect::new(u.x, u.y, u.w, (u.h - gap).max(24.0)), Some(d))
        } else {
            (body, None)
        };

        // Target links summary bar below the curve (`→ Out Pan +50% · + Bind`).
        let link_bar_h = theme.scale_px(20.0);
        let (plot_rect, link_rect) = if upper.h >= link_bar_h + theme.scale_px(42.0) {
            let (p, l) = upper.split_bottom(link_bar_h);
            (Rect::new(p.x, p.y, p.w, (p.h - gap).max(24.0)), Some(l))
        } else {
            (upper, None)
        };

        // Live LFO / Envelope waveform plot (reusing Voice Rack quick-card plot).
        dl.quad_full(
            plot_rect,
            QuadStyle::solid(theme.surface.canvas)
                .with_radius(theme.radii.badge)
                .with_border(theme.border.hairline, theme.stroke.hairline),
        );
        draw_quick_card_plot(dl, plot_rect.inset(3.0, 3.0), None, &m.visual, theme);
        dl.push_hit_rect(plot_rect, HitTarget::Rack(RackHit::ModulatorPill(m.mod_id)));

        // Target links ribbon.
        if let Some(lr) = link_rect {
            let font = theme.font.caption;
            let cw = theme.char_width(font).max(1.0);
            let summary = if m.links.is_empty() {
                "No target bound · click + Bind".to_string()
            } else {
                let first = &m.links[0];
                if m.links.len() == 1 {
                    format!("→ {} {}", first.target_label, first.amount_control.display)
                } else {
                    format!("→ {} (+{} more)", first.target_label, m.links.len() - 1)
                }
            };
            let bind_w = action_chip_width("+ Bind", theme);
            let show_bind = lr.w >= bind_w + theme.scale_px(56.0);
            let text_w = if show_bind {
                (lr.w - bind_w - gap).max(20.0)
            } else {
                lr.w
            };
            dl.text(
                Rect::new(lr.x, lr.y, text_w, lr.h),
                trim_label(&summary, (text_w / cw).floor().max(4.0) as usize),
                font,
                !m.links.is_empty(),
                if m.links.is_empty() {
                    theme.text.muted
                } else {
                    accent
                },
                TextAlign::Left,
            );
            if show_bind {
                let br = Rect::new(lr.right() - bind_w, lr.y, bind_w, lr.h);
                draw_strip_chip(
                    dl,
                    br,
                    None,
                    "+ Bind",
                    accent,
                    false,
                    false,
                    HitTarget::Rack(RackHit::AddModLink(m.mod_id)),
                    theme,
                );
            }
        }

        // Bottom hero rotary dials.
        if let Some(dr) = dials_rect {
            draw_pod_control_grid(
                dl,
                dr,
                &m.hero_controls,
                ControlHitDomain::RackParam,
                Some(m.hero_controls.len().min(3)),
                focused,
                theme,
            );
        }
    });
}

/// Draw one tall live Stereo FX card filling the full vertical stage height (live DSP curve plot +
/// curated primary rotary dials underneath).
fn draw_tall_effect_card(
    dl: &mut DisplayList,
    rect: Rect,
    slot_idx: usize,
    fx: &RackInsertCardView,
    focused: bool,
    theme: &Theme,
) {
    let accent = effect_accent(fx.bypassed, theme);
    dl.quad_full(
        rect,
        QuadStyle::gradient(theme.surface.elevated, theme.surface.recessed)
            .with_radius(theme.radii.panel)
            .with_border(theme.border.hairline, theme.stroke.hairline),
    );
    draw_glass_top_sheen(dl, rect, theme.radii.panel, theme.glass.highlight);
    dl.rounded(
        Rect::new(rect.x + 1.5, rect.y + 6.0, 2.5, (rect.h - 12.0).max(8.0)),
        theme.dimmed(
            accent,
            if fx.bypassed {
                theme.opacity.muted
            } else {
                theme.opacity.strong
            },
        ),
        1.25,
    );

    let inner = rect.inset(theme.scale_px(7.0), theme.scale_px(6.0));
    if inner.is_empty() {
        return;
    }

    dl.with_clip(inner, |dl| {
        let hdr_h = theme.scale_px(22.0);
        let (hdr, rest) = inner.split_top(hdr_h);
        let slot_tag = format!("FX{}", slot_idx + 1);
        let gr_badge = (!fx.bypassed && fx.gr_db > 0.1).then(|| format!("-{:.1}dB", fx.gr_db));
        draw_tall_card_header(
            dl,
            hdr,
            &slot_tag,
            &fx.name,
            gr_badge.as_deref(),
            accent,
            fx.bypassed,
            HitTarget::Rack(RackHit::ChainEffect(fx.device_id)),
            HitTarget::Rack(RackHit::ChainEffectBypass(fx.device_id)),
            theme,
        );

        let gap = theme.scale_px(4.0);
        let body = Rect::new(rest.x, rest.y + gap, rest.w, (rest.h - gap).max(0.0));
        if body.h < theme.scale_px(32.0) {
            return;
        }

        // Bottom 2–3 curated hero rotary dials (`ControlHitDomain::RackParam`).
        let dials_h = if !fx.hero_controls.is_empty() && body.h >= theme.scale_px(96.0) {
            (param_pill_strip_height(theme) + theme.scale_px(8.0)).min(body.h * 0.36)
        } else {
            0.0
        };
        let (vis_rect, dials_rect) = if dials_h > 0.0 {
            let (v, d) = body.split_bottom(dials_h);
            (Rect::new(v.x, v.y, v.w, (v.h - gap).max(32.0)), Some(d))
        } else {
            (body, None)
        };

        // Live DSP plot (EQ curve, Comp transfer, Limiter ceiling, Filter response, Delay taps, etc.).
        draw_effect_visual_only(
            dl,
            vis_rect,
            &fx.visual,
            EffectPresentation::Overview,
            fx.bypassed,
            theme,
        );
        // Clicking anywhere on the overview plot drills smoothly into full-width in-place editing.
        dl.push_hit_rect(
            vis_rect,
            HitTarget::Rack(RackHit::ChainEffect(fx.device_id)),
        );

        if let Some(dr) = dials_rect {
            draw_pod_control_grid(
                dl,
                dr,
                &fx.hero_controls,
                ControlHitDomain::RackParam,
                Some(fx.hero_controls.len().min(3)),
                focused,
                theme,
            );
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn draw_tall_card_header(
    dl: &mut DisplayList,
    hdr: Rect,
    badge: &str,
    name: &str,
    extra_badge: Option<&str>,
    accent: Color,
    bypassed: bool,
    open_hit: HitTarget,
    bypass_hit: HitTarget,
    theme: &Theme,
) {
    let font = theme.font.caption;
    let cw = theme.char_width(font).max(1.0);
    let gap = theme.scale_px(4.0);

    // Rightmost clickable `[BYP]` / `[ON]` toggle pill.
    let byp_lbl = if bypassed { "BYP" } else { "ON" };
    let byp_w = (byp_lbl.chars().count() as f32 * cw + theme.scale_px(10.0))
        .clamp(theme.scale_px(28.0), theme.scale_px(44.0));
    let byp_r = Rect::new(
        hdr.right() - byp_w,
        hdr.y + 1.0,
        byp_w,
        (hdr.h - 2.0).max(14.0),
    );
    let (bbg, bbdr, bfg) = if bypassed {
        theme.pill_colors(theme.accent.alert, false)
    } else {
        (
            theme.surface.recessed,
            theme.border.hairline,
            theme.text.muted,
        )
    };
    dl.panel(
        byp_r,
        bbg,
        bbdr,
        theme.radii.badge,
        theme.stroke.hairline,
        theme.glow.none,
    );
    dl.text(byp_r, byp_lbl, font, bypassed, bfg, TextAlign::Center);
    dl.push_hit_rect(byp_r, bypass_hit);

    let mut right_edge = byp_r.x - gap;
    if let Some(ex) = extra_badge {
        let ew = (ex.chars().count() as f32 * cw + theme.scale_px(8.0)).min(hdr.w * 0.28);
        if right_edge - ew > hdr.x + theme.scale_px(64.0) {
            let er = Rect::new(right_edge - ew, hdr.y + 1.0, ew, (hdr.h - 2.0).max(14.0));
            let (ebg, ebdr, efg) = theme.pill_colors(theme.accent.warning_key, false);
            dl.panel(
                er,
                ebg,
                ebdr,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.none,
            );
            dl.text(er, ex, font, true, efg, TextAlign::Center);
            right_edge = er.x - gap;
        }
    }

    // Left badge pill + clickable title area.
    let tag_w = (badge.chars().count() as f32 * cw + theme.scale_px(8.0))
        .clamp(theme.scale_px(28.0), theme.scale_px(48.0));
    let tag_r = Rect::new(hdr.x, hdr.y + 1.0, tag_w, (hdr.h - 2.0).max(14.0));
    dl.rounded(
        tag_r,
        theme.translucent_tint(accent, 0.85),
        theme.radii.badge,
    );
    dl.text(tag_r, badge, font, true, accent, TextAlign::Center);

    let title_x = tag_r.right() + gap;
    let title_w = (right_edge - title_x).max(0.0);
    if title_w >= cw * 2.0 {
        let max_c = (title_w / cw).floor().max(2.0) as usize;
        dl.text(
            Rect::new(title_x, hdr.y, title_w, hdr.h),
            trim_label(name, max_c),
            theme.font.small,
            !bypassed,
            if bypassed {
                theme.text.muted
            } else {
                theme.text.primary
            },
            TextAlign::Left,
        );
    }
    let click_r = Rect::new(hdr.x, hdr.y, (right_edge - hdr.x).max(0.0), hdr.h);
    dl.push_hit_rect(click_r, open_hit);
}

/// Slim right-hand `OUT` strip card shown beside tall chain cards in Overview mode:
/// clickable header (`OUT` → full Out stage) + vertical stereo peak/RMS/GR meter + Pan & Gain dials.
fn draw_compact_out_strip_card(
    dl: &mut DisplayList,
    area: Rect,
    view: &RackLensView,
    bus: &BusRackView,
    focused: bool,
    theme: &Theme,
) {
    let shell = CardShell::stage_glass(theme.radii.panel, theme.scale_px(7.0), theme.scale_px(6.0));
    let content = shell.draw(dl, area, theme);
    if content.is_empty() {
        return;
    }
    dl.with_clip(content, |dl| {
        let hdr_h = theme.scale_px(20.0);
        let (hdr, rest) = content.split_top(hdr_h);
        let is_master = view.role.is_master();
        let clipped = bus.meter.is_some_and(|m| m.clipped);
        let hot = bus.meter.is_some_and(|m| m.hot && !m.clipped);

        let (hdr_lbl, hdr_col) = if clipped {
            ("OUT · !CLIP", theme.meter.clip)
        } else if hot {
            ("OUT · HOT", theme.meter.hot)
        } else {
            ("OUT", role_accent(view.role, theme))
        };
        dl.text(
            hdr,
            hdr_lbl,
            theme.font.caption,
            true,
            hdr_col,
            TextAlign::Center,
        );
        dl.push_hit_rect(hdr, HitTarget::Rack(RackHit::ChainOut));

        let gap = theme.scale_px(4.0);
        let body = Rect::new(rest.x, rest.y + gap, rest.w, (rest.h - gap).max(0.0));
        if body.h < theme.scale_px(40.0) {
            return;
        }

        // Extract Pan & Gain rotary controls for direct 1-drag access right inside the OUT card.
        let pan_gain: Vec<ControlView> = [OutParam::Pan, OutParam::Gain]
            .into_iter()
            .filter_map(|param| {
                let target_addr = ParamRef::Out {
                    rack: view.rack_ref,
                    param,
                };
                bus.out_controls
                    .iter()
                    .find(|c| c.address == Some(target_addr))
                    .cloned()
            })
            .collect();

        let dial_h = param_pill_strip_height(theme);
        let stacked_dials_h =
            if !pan_gain.is_empty() && body.h >= dial_h * 2.0 + theme.scale_px(72.0) {
                (dial_h * pan_gain.len() as f32 + gap * pan_gain.len().saturating_sub(1) as f32)
                    .min(body.h * 0.48)
            } else if !pan_gain.is_empty() && body.h >= dial_h + theme.scale_px(56.0) {
                dial_h.min(body.h * 0.44)
            } else {
                0.0
            };

        let (meter_area, dials_area) = if stacked_dials_h > 0.0 {
            let (m, d) = body.split_bottom(stacked_dials_h);
            (Rect::new(m.x, m.y, m.w, (m.h - gap).max(28.0)), Some(d))
        } else {
            (body, None)
        };

        // Live stereo Peak/RMS/Hold + GR meter.
        draw_vertical_meter_block(dl, meter_area, bus, is_master, clipped, hot, theme);

        // Pan & Gain rotary dials (1-column stacked when tall, 2-column side-by-side when compact).
        if let Some(dr) = dials_area {
            let cols = if dr.h >= dial_h * 1.65 {
                1
            } else {
                pan_gain.len().max(1)
            };
            draw_pod_control_grid(
                dl,
                dr,
                &pan_gain,
                ControlHitDomain::RackParam,
                Some(cols),
                focused,
                theme,
            );
        }
    });
}

fn draw_vertical_meter_block(
    dl: &mut DisplayList,
    meter_body: Rect,
    bus: &BusRackView,
    is_master: bool,
    clipped: bool,
    hot: bool,
    theme: &Theme,
) {
    if meter_body.h < theme.scale_px(24.0) {
        return;
    }
    let norms = bus.meter_norms.unwrap_or_default();
    let show_gr = bus.gr_tag.is_some() && meter_body.w >= theme.scale_px(58.0);
    let gr_w = if show_gr { theme.scale_px(12.0) } else { 0.0 };
    let gap = theme.scale_px(5.0);
    let meter_w = (meter_body.w - gr_w - if show_gr { gap } else { 0.0 })
        .clamp(theme.scale_px(20.0), theme.scale_px(48.0));
    let total_w = meter_w + if show_gr { gap + gr_w } else { 0.0 };
    let sx = meter_body.x + ((meter_body.w - total_w) * 0.5).max(0.0);

    let foot_h = theme.scale_px(15.0);
    let (bars_r, foot_r) = if meter_body.h >= foot_h + theme.scale_px(24.0) {
        let (b, f) = meter_body.split_bottom(foot_h);
        (Rect::new(b.x, b.y, b.w, (b.h - 2.0).max(14.0)), Some(f))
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
}

/// Expanded `OUT` stage when clicking `[OUT]` on Bus / Return / Master Sound Racks:
/// shows incoming routed sources, large stereo/GR meter card, and full `OUT STRIP`, `SENDS`,
/// `SIDECHAIN DUCK`, and `MOD & MACROS` semantic pods.
fn draw_bus_out_stage(
    dl: &mut DisplayList,
    area: Rect,
    view: &RackLensView,
    bus: &BusRackView,
    focused: bool,
    theme: &Theme,
) {
    let gap = theme.scale_px(6.0).max(4.0);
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

    let pods_h = semantic_pods_height(&pods, area.w, area.h, theme);
    let (top_area, pods_area) = if !pods.is_empty() && pods_h > 0.0 && area.h >= pods_h + 68.0 {
        let th = (area.h - pods_h - gap).max(56.0);
        (
            Rect::new(area.x, area.y, area.w, th),
            Some(Rect::new(area.x, area.y + th + gap, area.w, pods_h)),
        )
    } else {
        (area, None)
    };

    // Upper card: Incoming sources + output routing summary (left) + live Stereo/GR meter (right).
    let meter_w = (top_area.w * 0.24).clamp(theme.scale_px(120.0), theme.scale_px(196.0));
    let show_split = top_area.w >= theme.scale_px(340.0);
    if show_split {
        let left_r = Rect::new(
            top_area.x,
            top_area.y,
            (top_area.w - meter_w - gap).max(120.0),
            top_area.h,
        );
        let right_r = Rect::new(left_r.right() + gap, top_area.y, meter_w, top_area.h);
        draw_incoming_sources_card(dl, left_r, view, bus, theme);
        let shell =
            CardShell::stage_glass(theme.radii.panel, theme.scale_px(8.0), theme.scale_px(8.0));
        let mc = shell.draw(dl, right_r, theme);
        let is_master = view.role.is_master();
        let clipped = bus.meter.is_some_and(|m| m.clipped);
        let hot = bus.meter.is_some_and(|m| m.hot && !m.clipped);
        draw_vertical_meter_block(dl, mc, bus, is_master, clipped, hot, theme);
    } else {
        draw_incoming_sources_card(dl, top_area, view, bus, theme);
    }

    if let Some(pr) = pods_area {
        draw_semantic_pods_row(dl, pr, &pods, ControlHitDomain::Rack, focused, theme);
    }
}

fn draw_incoming_sources_card(
    dl: &mut DisplayList,
    area: Rect,
    view: &RackLensView,
    bus: &BusRackView,
    theme: &Theme,
) {
    let shell =
        CardShell::stage_glass(theme.radii.panel, theme.scale_px(10.0), theme.scale_px(8.0));
    let inner = shell.draw(dl, area, theme);
    if inner.is_empty() {
        return;
    }
    dl.with_clip(inner, |dl| {
        let hdr_h = theme.scale_px(20.0);
        let (hdr, rest) = inner.split_top(hdr_h);
        dl.text(
            hdr,
            format!("SIGNAL ROUTING  ·  → {}", view.output_label),
            theme.font.caption,
            true,
            theme.text.secondary,
            TextAlign::Left,
        );
        let body = Rect::new(
            rest.x,
            rest.y + theme.scale_px(6.0),
            rest.w,
            (rest.h - theme.scale_px(6.0)).max(0.0),
        );
        let pill_h = theme.scale_px(22.0);
        let gap = theme.scale_px(5.0);
        let mut pills_bottom = body.y;
        if bus.incoming_sources.is_empty() {
            let empty_r = Rect::new(body.x, body.y, body.w, pill_h.min(body.h));
            dl.text(
                empty_r,
                "No upstream racks routed into this bus",
                theme.font.small,
                false,
                theme.text.muted,
                TextAlign::Left,
            );
            pills_bottom = empty_r.bottom();
        } else {
            let font = theme.font.caption;
            let cw = theme.char_width(font).max(1.0);
            let mut x = body.x;
            let mut y = body.y;
            let max_pills_y = body.y + (body.h * 0.45).max(pill_h + 2.0);
            for (src_name, src_role) in &bus.incoming_sources {
                let lbl = format!("← {src_name}");
                let w = (lbl.chars().count() as f32 * cw + theme.scale_px(16.0))
                    .clamp(theme.scale_px(60.0), theme.scale_px(156.0));
                if x + w > body.right() && x > body.x {
                    x = body.x;
                    y += pill_h + gap;
                }
                if y + pill_h > max_pills_y.min(body.bottom() + 1.0) {
                    break;
                }
                let pr = Rect::new(x, y, w.min(body.right() - x), pill_h);
                let scol = role_accent(*src_role, theme);
                dl.panel(
                    pr,
                    theme.surface.elevated,
                    theme.border.hairline,
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.none,
                );
                dl.rounded(
                    Rect::new(pr.x + 1.5, pr.y + 3.0, 2.0, (pr.h - 6.0).max(4.0)),
                    theme.dimmed(scol, theme.opacity.strong),
                    1.0,
                );
                let max_c = ((pr.w - theme.scale_px(10.0)) / cw).floor().max(3.0) as usize;
                dl.text(
                    pr.inset(theme.scale_px(5.0), 0.0),
                    trim_label(&lbl, max_c),
                    font,
                    false,
                    theme.text.secondary,
                    TextAlign::Left,
                );
                pills_bottom = pills_bottom.max(pr.bottom());
                x += pr.w + gap;
            }
        }

        // Fill remaining stage area with live bus stereo oscilloscope trace.
        let scope_y = pills_bottom + theme.scale_px(8.0);
        let scope_h = (body.bottom() - scope_y).max(0.0);
        if scope_h >= theme.scale_px(44.0) && body.w >= theme.scale_px(120.0) {
            let scope_r = Rect::new(body.x, scope_y, body.w, scope_h);
            dl.quad_full(
                scope_r,
                QuadStyle::solid(theme.surface.canvas)
                    .with_radius(theme.radii.badge)
                    .with_border(theme.border.hairline, theme.stroke.hairline),
            );
            Oscilloscope::new(&bus.live_waveform, role_accent(view.role, theme)).draw(
                dl,
                scope_r.inset(4.0, 4.0),
                theme,
            );
        }
    });
}

/// Full-width in-place Effect editor rendered inside any Sound Rack Lens (`Voice`, `Bus`,
/// `Return`, or `Master`) when `chain_focus == RackChainFocus::Effect(id)`.
pub(super) fn draw_inline_effect_stage(
    dl: &mut DisplayList,
    area: Rect,
    _view: &RackLensView,
    fx: &cadence_app::view::EffectDeckView,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    if area.is_empty() {
        return;
    }
    let gap = theme.scale_px(4.0);
    let body = if area.h >= theme.scale_px(124.0) {
        let hdr_h = theme.scale_px(22.0);
        let (bar, rest) = area.split_top(hdr_h);
        draw_inline_drill_bar(
            dl,
            bar,
            &format!("{}  ·  {}", fx.kind_label, fx.name),
            effect_accent(fx.bypassed, theme),
            fx.bypassed,
            HitTarget::Rack(RackHit::ChainEffectBypass(fx.id)),
            theme,
        );
        Rect::new(rest.x, rest.y + gap, rest.w, (rest.h - gap).max(0.0))
    } else {
        area
    };
    draw_effect_body(dl, body, fx, focused, mode, theme);
}

/// Full-width in-place Rack Modulator (`Lfo` or `Env`) editor rendered inside any Sound Rack Lens
/// when `chain_focus == RackChainFocus::Modulator(mid)`:
/// left live LFO/Env visual + parameter pods, right `MOD TARGETS & LINKS` panel.
pub(super) fn draw_inline_modulator_stage(
    dl: &mut DisplayList,
    area: Rect,
    _view: &RackLensView,
    m: &RackModCardView,
    focused: bool,
    theme: &Theme,
) {
    if area.is_empty() {
        return;
    }
    let accent = modulator_accent(m.is_lfo, m.bypassed, theme);
    let gap = theme.scale_px(6.0).max(4.0);
    let body = if area.h >= theme.scale_px(124.0) {
        let hdr_h = theme.scale_px(22.0);
        let (bar, rest) = area.split_top(hdr_h);
        draw_inline_drill_bar(
            dl,
            bar,
            &format!("{}  ·  {}", m.tag, m.name),
            accent,
            m.bypassed,
            HitTarget::Rack(RackHit::ModulatorBypass(m.mod_id)),
            theme,
        );
        Rect::new(
            rest.x,
            rest.y + theme.scale_px(4.0),
            rest.w,
            (rest.h - theme.scale_px(4.0)).max(0.0),
        )
    } else {
        area
    };

    let show_links_panel = body.w >= theme.scale_px(420.0);
    let (left_stage, right_panel) = if show_links_panel {
        let rw = (body.w * 0.32).clamp(theme.scale_px(176.0), theme.scale_px(296.0));
        let lw = (body.w - rw - gap).max(theme.scale_px(180.0));
        (
            Rect::new(body.x, body.y, lw, body.h),
            Some(Rect::new(body.x + lw + gap, body.y, rw, body.h)),
        )
    } else {
        (body, None)
    };

    // Left: live LFO / Env visualizer + bottom semantic parameter pods.
    let pods_h = semantic_pods_height(&m.pods, left_stage.w, left_stage.h, theme);
    let (vis_area, pods_area) =
        if !m.pods.is_empty() && pods_h > 0.0 && left_stage.h >= pods_h + theme.scale_px(60.0) {
            let vh = (left_stage.h - pods_h - gap).max(theme.scale_px(52.0));
            (
                Rect::new(left_stage.x, left_stage.y, left_stage.w, vh),
                Some(Rect::new(
                    left_stage.x,
                    left_stage.y + vh + gap,
                    left_stage.w,
                    pods_h,
                )),
            )
        } else {
            (left_stage, None)
        };

    draw_module_visual(dl, vis_area, &m.visual, theme);
    if let Some(pr) = pods_area {
        draw_semantic_pods_row(dl, pr, &m.pods, ControlHitDomain::Rack, focused, theme);
    }

    // Right: `MOD TARGETS & LINKS` sidebar (trigger lane selector, bound links with bipolar depth
    // dials + remove `×`, and `[+ Bind Target]` radial launcher).
    if let Some(rp) = right_panel {
        draw_mod_targets_sidebar(dl, rp, m, accent, focused, theme);
    }
}

fn draw_inline_drill_bar(
    dl: &mut DisplayList,
    bar: Rect,
    title: &str,
    accent: Color,
    bypassed: bool,
    bypass_hit: HitTarget,
    theme: &Theme,
) {
    dl.with_clip(bar, |dl| {
        let font = theme.font.caption;
        let cw = theme.char_width(font).max(1.0);
        let gap = theme.scale_px(6.0);

        let back_lbl = "← Overview";
        let back_w = action_chip_width(back_lbl, theme);
        let back_r = Rect::new(
            bar.x,
            bar.y + 1.0,
            back_w.min(bar.w),
            (bar.h - 2.0).max(14.0),
        );
        draw_strip_chip(
            dl,
            back_r,
            None,
            back_lbl,
            theme.text.secondary,
            false,
            false,
            HitTarget::Rack(RackHit::ChainOverview),
            theme,
        );

        let byp_lbl = if bypassed { "BYPASSED" } else { "ACTIVE" };
        let byp_w = action_chip_width(byp_lbl, theme);
        let byp_r = Rect::new(
            bar.right() - byp_w,
            bar.y + 1.0,
            byp_w,
            (bar.h - 2.0).max(14.0),
        );
        let (bbg, bbdr, bfg) =
            theme.pill_colors(if bypassed { theme.accent.alert } else { accent }, false);
        dl.panel(
            byp_r,
            bbg,
            bbdr,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.subtle,
        );
        dl.text(byp_r, byp_lbl, font, true, bfg, TextAlign::Center);
        dl.push_hit_rect(byp_r, bypass_hit);

        let tx = back_r.right() + gap;
        let tw = (byp_r.x - gap - tx).max(0.0);
        if tw >= cw * 4.0 {
            let max_c = (tw / cw).floor().max(4.0) as usize;
            dl.text(
                Rect::new(tx, bar.y, tw, bar.h),
                trim_label(title, max_c),
                theme.font.small,
                true,
                theme.text.primary,
                TextAlign::Left,
            );
        }
    });
}

fn draw_mod_targets_sidebar(
    dl: &mut DisplayList,
    rect: Rect,
    m: &RackModCardView,
    accent: Color,
    focused: bool,
    theme: &Theme,
) {
    let shell = CardShell::stage_glass(theme.radii.panel, theme.scale_px(8.0), theme.scale_px(8.0));
    let inner = shell.draw(dl, rect, theme);
    if inner.is_empty() {
        return;
    }
    dl.with_clip(inner, |dl| {
        let gap = theme.scale_px(5.0);
        let font = theme.font.caption;
        let cw = theme.char_width(font).max(1.0);

        let mut stack = VStack::new(inner, gap);
        let hdr_h = theme.scale_px(18.0);
        let hdr = stack.take(hdr_h);
        dl.text(
            hdr,
            "MOD TARGETS & LINKS",
            font,
            true,
            theme.text.muted,
            TextAlign::Left,
        );

        // Trigger Lane selector row (`TRIGGER: Any Incoming` / lane name — click cycles).
        let trig_h = theme.scale_px(24.0);
        if stack.fits(trig_h + theme.scale_px(32.0)) {
            let tr = stack.take(trig_h);
            dl.panel(
                tr,
                theme.surface.recessed,
                theme.border.hairline,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.none,
            );
            let trig_lbl = format!("Trigger: {} ▸", m.trigger_lane_label);
            let max_c = ((tr.w - theme.scale_px(10.0)) / cw).floor().max(4.0) as usize;
            dl.text(
                tr.inset(theme.scale_px(5.0), 0.0),
                trim_label(&trig_lbl, max_c),
                font,
                false,
                theme.text.secondary,
                TextAlign::Left,
            );
            dl.push_hit_rect(tr, HitTarget::Rack(RackHit::ModulatorTriggerLane(m.mod_id)));
        }

        // Reserve bottom `[+ Bind Target]` button.
        let btn_h = theme.scale_px(24.0);
        let rem = stack.take_remaining();
        let (list_area, bind_area) = if rem.h >= btn_h + theme.scale_px(24.0) {
            let (l, b) = rem.split_bottom(btn_h);
            (Rect::new(l.x, l.y, l.w, (l.h - gap).max(0.0)), Some(b))
        } else {
            (rem, None)
        };

        if m.links.is_empty() {
            dl.text(
                list_area,
                "No links yet · click + Bind Target to modulate Out Pan, Gain, Sends, or FX",
                font,
                false,
                theme.text.muted,
                TextAlign::Left,
            );
        } else {
            let row_h = (param_pill_strip_height(theme) + theme.scale_px(6.0))
                .clamp(theme.scale_px(44.0), theme.scale_px(66.0));
            let mut y = list_area.y;
            for link in &m.links {
                if y + theme.scale_px(34.0) > list_area.bottom() + 1.0 {
                    break;
                }
                let rh = row_h.min((list_area.bottom() - y).max(theme.scale_px(34.0)));
                let row = Rect::new(list_area.x, y, list_area.w, rh);
                dl.panel(
                    row,
                    theme.surface.elevated,
                    theme.border.hairline,
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.none,
                );
                let ri = row.inset(theme.scale_px(5.0), theme.scale_px(3.0));
                let del_w = theme.scale_px(20.0);
                let dial_w = theme.scale_px(62.0).min(ri.w * 0.42);
                let lbl_w = (ri.w - dial_w - del_w - gap * 2.0).max(24.0);

                let lbl_r = Rect::new(ri.x, ri.y, lbl_w, ri.h);
                let max_c = (lbl_w / cw).floor().max(4.0) as usize;
                dl.text(
                    lbl_r,
                    trim_label(&link.target_label, max_c),
                    font,
                    true,
                    theme.text.primary,
                    TextAlign::Left,
                );

                let dial_r = Rect::new(lbl_r.right() + gap, ri.y, dial_w, ri.h);
                draw_pod_control_grid(
                    dl,
                    dial_r,
                    std::slice::from_ref(&link.amount_control),
                    ControlHitDomain::RackParam,
                    Some(1),
                    focused,
                    theme,
                );

                let del_r = Rect::new(
                    ri.right() - del_w,
                    ri.y + (ri.h - del_w).max(0.0) * 0.5,
                    del_w,
                    del_w.min(ri.h),
                );
                dl.panel(
                    del_r,
                    theme.surface.recessed,
                    theme.border.hairline,
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.none,
                );
                dl.text(del_r, "×", font, true, theme.text.muted, TextAlign::Center);
                dl.push_hit_rect(del_r, HitTarget::Rack(RackHit::RemoveModLink(link.link_id)));

                y += rh + gap;
            }
        }

        if let Some(ba) = bind_area {
            let (bg, bdr, fg) = theme.pill_colors(accent, false);
            dl.panel(
                ba,
                bg,
                bdr,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.subtle,
            );
            dl.text(ba, "+ Bind Target", font, true, fg, TextAlign::Center);
            dl.push_hit_rect(ba, HitTarget::Rack(RackHit::AddModLink(m.mod_id)));
        }
    });
}
