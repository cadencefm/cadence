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

pub(crate) fn draw_rack(
    dl: &mut DisplayList,
    area: Rect,
    view: &RackLensView,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    let zoom_tag = match &view.visual {
        RackLensVisualView::Voice(rack) if rack.active_tab == RackTab::Patchbay => rack
            .patchbay
            .viewport
            .zoom_badge()
            .map_or_else(String::new, |label| format!("  ·  {label}")),
        _ => String::new(),
    };
    let badge = if view.output_label.is_empty() {
        (!zoom_tag.is_empty()).then(|| zoom_tag.trim().to_string())
    } else {
        Some(format!("→ {}{zoom_tag}", view.output_label))
    };
    let title = match view.role {
        RackRole::Voice => format!("SOUND RACK  ·  {}", view.name),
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
    dl.with_lens_geometry(inner, theme, |dl, inner, theme| match &view.visual {
        RackLensVisualView::Voice(voice) => {
            draw_voice_rack_deck(dl, inner, view, voice, focused, mode, theme);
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

fn draw_voice_rack_deck(
    dl: &mut DisplayList,
    area: Rect,
    view: &RackLensView,
    rack: &VoiceRackView,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    // Top bar: Mode Tabs (`Panel | Patchbay | Zones`) + active zone badge (when multi-zone).
    let (tab_bar, body) = area.split_top(deck_tab_bar_height(theme));
    draw_rack_mode_bar(dl, tab_bar, rack, theme);

    if body.h < 44.0 {
        return;
    }

    match rack.active_tab {
        RackTab::Panel => panel::draw_panel_tab(
            dl,
            body,
            view,
            rack,
            rack.strip_scroll,
            focused,
            mode,
            theme,
        ),
        RackTab::Patchbay => patchbay::draw_patchbay_tab(dl, body, &rack.patchbay, theme),
        RackTab::Zones => zones::draw_zones_tab(
            dl,
            body,
            view,
            rack,
            rack.strip_scroll,
            focused,
            mode,
            theme,
        ),
    }
}

fn draw_rack_mode_bar(dl: &mut DisplayList, bar: Rect, rack: &VoiceRackView, theme: &Theme) {
    let zone_badge = (rack.active_tab == RackTab::Patchbay
        && rack.zone_count > 1
        && !rack.active_zone_name.is_empty())
    .then(|| format!("ZONE: {} ({}z)", rack.active_zone_name, rack.zone_count));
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
    crate::decks::vis::draw_card_header(
        dl,
        hdr,
        title,
        right,
        color,
        theme.text.secondary,
        true,
        theme,
    );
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
