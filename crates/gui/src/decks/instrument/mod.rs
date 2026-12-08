//! GPU Unified Eurorack Modular Instrument Deck (`Rack`):
//! - Header + mode tabs (`Panel | Patchbay | Zones`), active zone badge, channel output badge,
//!   and contextual shortcut hints.
//! - `Panel`: scrollable horizontal module pill strip (`Quick` pins + zone modules) + dedicated
//!   live GPU visualizers for all 12 `ModuleVisualView` variants (`PinnedOverview`, `Vco`,
//!   `Sampler`, `Noise`, `Env`, `Lfo`, `Filter`, `Vca`, `Drive`, `LoFi`, `Resonator`, `Out`) + control list.
//! - `Patchbay`: multi-column Eurorack node-and-cable graph delegated strictly to
//!   [`crate::decks::cable_graph`] (SPOT) with semantic cable colors, inline attenuverter pills,
//!   ASCII `"z-1"` dashed feedback cables, selected-cable halo, and footer summary + live scope.
//! - `Zones`: scrollable horizontal Zone pill strip + 2D Key × Velocity map with 1:1 chromatic
//!   piano strip + live dry oscilloscope + zone/voice/rack control list.
//!
//! Zero duplicated DSP math (all curves pre-sampled via `cadence_core::dsp::*` in `cadence-app`),
//! zero hardcoded RGBA outside `theme.rs`, and strictly balanced clips via `DisplayList::with_clip`.
mod panel;
mod patchbay;
mod visuals;
mod zones;

#[cfg(test)]
mod tests;

use crate::chrome::{
    deck_tab_bar_height, draw_deck_frame, draw_deck_tab_bar, DeckFrameSpec, DeckTabBarSpec,
};
use crate::decks::object::{draw_control_list_for, ControlHitDomain};
pub(super) use crate::decks::vis::{draw_card_panel, draw_dry_scope_card};
use crate::display::{DisplayList, Rect};
use crate::hit::{HitTarget, RackHit};
use crate::theme::{Color, Theme};
use crate::widgets::{draw_param_pill_strip, param_pill_strip_height, Oscilloscope};
use cadence_app::view::{
    InstrumentDeckView, InstrumentVisualView, ModuleKindTag, RackDeckView, RackTab, UiModeKind,
};

#[cfg(test)]
pub(crate) fn draw_instrument(
    dl: &mut DisplayList,
    area: Rect,
    view: &InstrumentDeckView,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    draw_instrument_with_zoom(dl, area, view, 1.0, 1.0, focused, mode, theme);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_instrument_with_zoom(
    dl: &mut DisplayList,
    area: Rect,
    view: &InstrumentDeckView,
    patchbay_zoom_h: f32,
    patchbay_zoom_v: f32,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    let zh = if patchbay_zoom_h.is_finite() {
        patchbay_zoom_h.clamp(0.5, 2.5)
    } else {
        1.0
    };
    let zv = if patchbay_zoom_v.is_finite() {
        patchbay_zoom_v.clamp(0.5, 2.5)
    } else {
        1.0
    };
    let is_patchbay = matches!(
        &view.visual,
        InstrumentVisualView::Rack(r) if r.active_tab == RackTab::Patchbay
    );
    let zoom_tag = if is_patchbay && ((zh - 1.0).abs() > 0.02 || (zv - 1.0).abs() > 0.02) {
        format!("  ·  H {:.0}% V {:.0}%", zh * 100.0, zv * 100.0)
    } else {
        String::new()
    };
    let badge = if view.channel_name.is_empty() {
        Some(format!("P presets · r rename{zoom_tag}"))
    } else if area.w >= 560.0 {
        Some(format!(
            "P presets · r rename  ·  → {}{zoom_tag}",
            view.channel_name
        ))
    } else {
        Some(format!("P presets · → {}{zoom_tag}", view.channel_name))
    };
    let title = format!("RACK  ·  {}", view.name);
    let inner = draw_deck_frame(
        dl,
        area,
        &DeckFrameSpec {
            title: &title,
            right_badge: badge.as_deref(),
            accent: theme.accent.focus,
            focused,
            mode,
        },
        theme,
    );
    if inner.w < 160.0 || inner.h < 60.0 {
        return;
    }
    dl.with_clip(inner, |dl| match &view.visual {
        InstrumentVisualView::Rack(rack) => {
            draw_rack_deck(dl, inner, view, rack, zh, zv, focused, mode, theme);
        }
        InstrumentVisualView::Missing => {
            if !view.controls.is_empty() && inner.h <= param_pill_strip_height(theme) + 24.0 {
                draw_param_pill_strip(
                    dl,
                    inner,
                    &view.controls,
                    view.control_cursor,
                    ControlHitDomain::Rack,
                    focused,
                    mode,
                    theme,
                );
            } else {
                draw_control_list_for(
                    dl,
                    inner,
                    &view.controls,
                    view.control_cursor,
                    ControlHitDomain::Rack,
                    theme,
                );
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn draw_rack_deck(
    dl: &mut DisplayList,
    area: Rect,
    view: &InstrumentDeckView,
    rack: &RackDeckView,
    patchbay_zoom_h: f32,
    patchbay_zoom_v: f32,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    // Top bar: Mode Tabs (`Panel | Patchbay | Zones`) + active zone badge (when multi-zone) + hints.
    let (tab_bar, body) = area.split_top(deck_tab_bar_height(theme));
    draw_rack_mode_bar(dl, tab_bar, rack, focused, mode, theme);

    if body.h < 44.0 {
        return;
    }

    match rack.active_tab {
        RackTab::Panel => panel::draw_panel_tab(dl, body, view, rack, focused, mode, theme),
        RackTab::Patchbay => patchbay::draw_patchbay_tab(
            dl,
            body,
            &rack.patchbay,
            patchbay_zoom_h,
            patchbay_zoom_v,
            theme,
        ),
        RackTab::Zones => zones::draw_zones_tab(dl, body, view, rack, focused, mode, theme),
    }
}

fn draw_rack_mode_bar(
    dl: &mut DisplayList,
    bar: Rect,
    rack: &RackDeckView,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    let zone_badge = (rack.active_tab != RackTab::Zones
        && rack.zone_count > 1
        && !rack.active_zone_name.is_empty())
    .then(|| format!("ZONE: {} ({}z)", rack.active_zone_name, rack.zone_count));
    let edit_active = focused && mode == UiModeKind::Edit;
    let hint = match (rack.active_tab, edit_active) {
        (RackTab::Panel, true) => {
            "h/l param pill · k/j adjust · [/] mod · 0 reset · = exact · ; bind · Esc normal"
        }
        (RackTab::Panel, false) => "H/L tab · [/] mod · j/k param · e sculpt · ; menu · p pin",
        (RackTab::Patchbay, true) => "h/l cable amt · j/k cable · c patch · x cut · Esc normal",
        (RackTab::Patchbay, false) => {
            "H/L tab · hjkl node · w/b cable · e edit · ; menu · c/C/x cable"
        }
        (RackTab::Zones, true) => "h/l adjust · j/k param · J/K reorder · ; bind · Esc normal",
        (RackTab::Zones, false) => "H/L tab · h/l zone · j/k param · e edit · ; menu · a/d/x zone",
    };
    let tab_labels: Vec<(&'static str, bool)> = rack
        .tabs
        .iter()
        .map(|&(_, label, active)| (label, active))
        .collect();
    let tab_hits: Vec<HitTarget> = rack
        .tabs
        .iter()
        .map(|&(tab, _, _)| HitTarget::Rack(RackHit::Tab(tab)))
        .collect();
    draw_deck_tab_bar(
        dl,
        bar,
        &DeckTabBarSpec {
            tabs: &tab_labels,
            tab_hits: &tab_hits,
            active_accent: theme.accent.focus,
            badge: zone_badge.as_deref().map(|b| (b, theme.accent.modulation)),
            right_hint: Some(hint),
        },
        theme,
    );
}

// -----------------------------------------------------------------------------
// Shared Pure-Theme Semantic Colors & Card / Scope Painters
// -----------------------------------------------------------------------------

pub(super) fn module_tag_accent(tag: ModuleKindTag, theme: &Theme) -> Color {
    theme.module_tag_accent(tag)
}

pub(super) fn split_main_and_scope(area: Rect) -> (Rect, Option<Rect>) {
    let scope_w = (area.w * 0.21).clamp(112.0, 172.0);
    crate::decks::vis::split_side_card(area, 460.0, scope_w)
}

pub(super) fn draw_simple_card_header(
    dl: &mut DisplayList,
    hdr: Rect,
    title: &str,
    right: Option<&str>,
    color: Color,
    theme: &Theme,
) {
    crate::decks::vis::draw_card_header(dl, hdr, title, right, color, true, theme);
}

pub(super) fn draw_badge_header(
    dl: &mut DisplayList,
    hdr: Rect,
    badges: &[(&str, Color)],
    title: &str,
    right_summary: Option<&str>,
    title_color: Color,
    theme: &Theme,
) {
    crate::decks::vis::draw_badge_header(
        dl,
        hdr,
        badges,
        title,
        right_summary,
        title_color,
        false,
        theme,
    );
}

pub(super) fn draw_compact_scope_strip(
    dl: &mut DisplayList,
    rect: Rect,
    waveform: &[f32],
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }
    dl.with_clip(rect, |dl| {
        Oscilloscope::new(waveform, theme.accent.focus)
            .stroke_width(1.45)
            .fill_alpha(Some(0.14))
            .framed(true)
            .show_graticules(true)
            .trigger_lock(true)
            .draw(dl, rect, theme);
    });
}
