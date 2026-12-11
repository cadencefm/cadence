//! GPU Unified Sound Rack Lens (`Voice`, `Bus`, `Return`, and `Master`):
//! - Voice Racks: Header + mode tabs (`Panel | Patchbay | Zones`), active zone badge, live GPU
//!   visualizers for all 12 `ModuleVisualView` variants, Eurorack Patchbay, and 2D Zone Map.
//! - Bus / Return / Master Racks: Signal routing bar (incoming sources → output), interactive
//!   stereo FX chain bay, live stereo/GR meter card, and terminal `Out` strip rotary pods.
//!
//! Zero duplicated DSP math (all curves pre-sampled via `cadence_core::dsp::*` in `cadence-app`),
//! zero hardcoded RGBA outside `theme.rs`, and strictly balanced clips via `DisplayList::with_clip`.
mod bus;
pub(crate) mod cards;
mod panel;
mod patchbay;
mod visuals;
mod zones;

#[cfg(test)]
mod tests;

use crate::chrome::{
    deck_tab_bar_height, draw_deck_frame, draw_deck_tab_bar, DeckFrameSpec, DeckTabBarSpec,
};
pub(super) use crate::decks::vis::draw_card_panel;
use crate::display::{DisplayList, Rect};
use crate::hit::{HitTarget, RackHit};
use crate::theme::{Color, Theme};
use crate::widgets::draw_param_pill_strip;
use crate::widgets::param_pill_strip::ControlHitDomain;
use cadence_app::view::{
    ModuleKindTag, RackLensView, RackLensVisualView, RackRole, RackTab, UiModeKind, VoiceRackView,
};

#[cfg(test)]
pub(crate) fn draw_rack(
    dl: &mut DisplayList,
    area: Rect,
    view: &RackLensView,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    draw_rack_with_zoom(dl, area, view, 1.0, 1.0, focused, mode, theme);
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn draw_rack_with_zoom(
    dl: &mut DisplayList,
    area: Rect,
    view: &RackLensView,
    patchbay_zoom_h: f32,
    patchbay_zoom_v: f32,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    draw_rack_with_zoom_and_scroll(
        dl,
        area,
        view,
        patchbay_zoom_h,
        patchbay_zoom_v,
        None,
        None,
        0,
        focused,
        mode,
        theme,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn draw_rack_with_zoom_and_scroll(
    dl: &mut DisplayList,
    area: Rect,
    view: &RackLensView,
    patchbay_zoom_h: f32,
    patchbay_zoom_v: f32,
    patchbay_col_scroll: Option<usize>,
    patchbay_row_scroll: Option<usize>,
    rack_strip_scroll: usize,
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
        RackLensVisualView::Voice(r) if r.active_tab == RackTab::Patchbay
    );
    let zoom_tag = if is_patchbay && ((zh - 1.0).abs() > 0.02 || (zv - 1.0).abs() > 0.02) {
        format!("  ·  H {:.0}% V {:.0}%", zh * 100.0, zv * 100.0)
    } else {
        String::new()
    };
    let badge = if view.output_label.is_empty() {
        (!zoom_tag.is_empty()).then(|| zoom_tag.trim().to_string())
    } else {
        Some(format!("→ {}{zoom_tag}", view.output_label))
    };
    let title = match view.role {
        RackRole::Voice => format!("RACK  ·  {}", view.name),
        RackRole::Bus => format!("BUS RACK  ·  {}", view.name),
        RackRole::Return => format!("RETURN RACK  ·  {}", view.name),
        RackRole::Master => "MASTER RACK".to_string(),
    };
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
        RackLensVisualView::Voice(voice) => {
            draw_voice_rack_deck(
                dl,
                inner,
                view,
                voice,
                zh,
                zv,
                patchbay_col_scroll,
                patchbay_row_scroll,
                rack_strip_scroll,
                focused,
                mode,
                theme,
            );
        }
        RackLensVisualView::Bus(bus_view) => {
            bus::draw_bus_rack_deck(dl, inner, view, bus_view, focused, mode, theme);
        }
        RackLensVisualView::Missing => {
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
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn draw_voice_rack_deck(
    dl: &mut DisplayList,
    area: Rect,
    view: &RackLensView,
    rack: &VoiceRackView,
    patchbay_zoom_h: f32,
    patchbay_zoom_v: f32,
    patchbay_col_scroll: Option<usize>,
    patchbay_row_scroll: Option<usize>,
    rack_strip_scroll: usize,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    // Top bar: Mode Tabs (`Panel | Patchbay | Zones`) + active zone badge (when multi-zone).
    let (tab_bar, body) = area.split_top(deck_tab_bar_height(theme));
    draw_rack_mode_bar(dl, tab_bar, rack, focused, mode, theme);

    if body.h < 44.0 {
        return;
    }

    match rack.active_tab {
        RackTab::Panel => panel::draw_panel_tab(
            dl,
            body,
            view,
            rack,
            rack_strip_scroll,
            focused,
            mode,
            theme,
        ),
        RackTab::Patchbay => patchbay::draw_patchbay_tab(
            dl,
            body,
            &rack.patchbay,
            patchbay_zoom_h,
            patchbay_zoom_v,
            patchbay_col_scroll,
            patchbay_row_scroll,
            theme,
        ),
        RackTab::Zones => zones::draw_zones_tab(
            dl,
            body,
            view,
            rack,
            rack_strip_scroll,
            focused,
            mode,
            theme,
        ),
    }
}

fn draw_rack_mode_bar(
    dl: &mut DisplayList,
    bar: Rect,
    rack: &VoiceRackView,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    let zone_badge = (rack.active_tab == RackTab::Patchbay
        && rack.zone_count > 1
        && !rack.active_zone_name.is_empty())
    .then(|| format!("ZONE: {} ({}z)", rack.active_zone_name, rack.zone_count));
    let _ = (focused, mode);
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
            right_hint: None,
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
