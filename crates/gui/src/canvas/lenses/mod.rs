//! Modular Full-Stage Graphic Lenses (`LensView` / `LensBodyView`) rendered in `BaseFloat`
//! as a centered floating glass stage over a dimmed Starfield scrim with `0.0 px` overlap
//! against the floating Arrangement Ribbon and 4 tucked Corner Moons.
//!
//! Co-emits [`HitTarget::LensStage`] (input isolation firewall) and typed
//! [`HitTarget::LensHandle`] regions across all 11 Lens kinds.

pub mod chrome;
mod conductor_orbit;
mod dsp_stage;
pub mod geometry;
mod mix_confluence;
mod mix_primitives;
mod phrase_bloom;
mod rhythm_transform;
mod sampler_slice;

use crate::canvas::corner_moons::corner_moon_rect;
use crate::display::{DisplayList, QuadStyle, Rect};
use crate::hit::{HitShape, HitTarget};
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
pub use cadence_app::lens::{
    LENS_HANDLE_2D_POINT, LENS_HANDLE_BUS_CORE, LENS_HANDLE_BUS_DESTINATION,
    LENS_HANDLE_BUS_FEEDER, LENS_HANDLE_BUS_INSERT, LENS_HANDLE_BUS_STRIP, LENS_HANDLE_CLOSE,
    LENS_HANDLE_CORNER_MOON, LENS_HANDLE_EUCLID_STEP, LENS_HANDLE_FADER, LENS_HANDLE_FILTER_MODE,
    LENS_HANDLE_HARMONY_OP, LENS_HANDLE_LOOP_REGION, LENS_HANDLE_MACRO_TARGET,
    LENS_HANDLE_NOTE_EVENT, LENS_HANDLE_ORBIT_PART, LENS_HANDLE_ORBIT_STANDBY,
    LENS_HANDLE_PAD_ZONE, LENS_HANDLE_PARAM_ROW, LENS_HANDLE_SEND_BAR, LENS_HANDLE_SLICE,
    LENS_HANDLE_ZERO_SNAP, MASTER_INSERT_HANDLE_STRIDE,
};
use cadence_app::view::prelude::{LensKind, MoonCorner, SignalKind};
use cadence_app::view::{LensBodyView, LensView};
pub use geometry::{
    full_stage_dsp_plot_rect, lens_header_and_body_rects, lens_header_height, lens_stage_rect,
    master_soundstage_field_rect, workspace_footer_height, workspace_lens_stage_rect,
    LENS_CORNER_RADIUS_PX, LENS_HANDLE_CURVE_POINT_PILL, LENS_HANDLE_NOTE_GATE,
    LENS_HANDLE_PHRASE_COMPOSE, LENS_HANDLE_PHRASE_GHOSTS, LENS_HANDLE_SAMPLER_LOOP_MODE,
    LENS_HANDLE_SCULPT, LENS_HANDLE_TUPLET_BACKDROP, LENS_HANDLE_TUPLET_OPTION,
};

/// Frame-local lookup mapping `(target_kind, target_index)` handles emitted inside the active Lens
/// to exact logical bounds and focal `[x, y]` centers for element-scoped Radials and `f`-Flash badges.
#[derive(Default, Debug, Clone)]
pub struct LensAnchorRegistry {
    entries: Vec<((u16, u32), Rect, [f32; 2])>,
}

impl LensAnchorRegistry {
    #[inline]
    pub fn record_anchor(&mut self, kind: u16, index: u32, bounds: Rect, center: [f32; 2]) {
        let key = (kind, index);
        if let Some(slot) = self.entries.iter_mut().find(|(k, _, _)| *k == key) {
            slot.1 = bounds;
            slot.2 = center;
        } else {
            self.entries.push((key, bounds, center));
        }
    }

    #[inline]
    pub fn record_rect(&mut self, kind: u16, index: u32, bounds: Rect) {
        self.record_anchor(kind, index, bounds, bounds.center());
    }

    #[inline]
    pub fn record_circle(&mut self, kind: u16, index: u32, center: [f32; 2], radius: f32) {
        let r = radius.max(2.0);
        let bounds = Rect::new(center[0] - r, center[1] - r, r * 2.0, r * 2.0);
        self.record_anchor(kind, index, bounds, center);
    }

    #[inline]
    pub fn get(&self, target: (u16, u32)) -> Option<(Rect, [f32; 2])> {
        self.entries
            .iter()
            .find(|(k, _, _)| *k == target)
            .map(|&(_, b, c)| (b, c))
    }
}

/// Resolve the semantic accent color for `kind` from `theme`.
pub fn lens_kind_accent(kind: LensKind, theme: &Theme) -> Color {
    match kind {
        LensKind::ConductorOrbit => theme.domain_color(SignalKind::Score),
        LensKind::PhraseBloom | LensKind::PolyrhythmMatrix | LensKind::TransformDiff => {
            theme.accent.focus
        }
        LensKind::WaveformSlice | LensKind::Oscilloscope => theme.accent.playhead,
        LensKind::BodeEq => theme.accent.edit,
        LensKind::AdsrCurve => theme.accent.modulation,
        LensKind::TransferGr => theme.accent.warning_key,
        LensKind::SpaceTapModal | LensKind::SoundstageMacro => theme.accent.focus,
    }
}

/// Render the Lens glass stage card, header bar, and active [`LensBodyView`] inside `stage`,
/// populating `anchors` and returning the active element's focal `[x, y]` center.
pub fn draw_lens_canvas(
    dl: &mut DisplayList,
    stage: Rect,
    lens: &LensView,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let border = theme.starfield.glass_border.mix(accent, 0.45);
    dl.quad_full(
        stage,
        QuadStyle {
            color_top: theme.starfield.lens_stage_top,
            color_bottom: theme.starfield.lens_stage_bottom,
            radius: LENS_CORNER_RADIUS_PX,
            border_color: border,
            border_width: 1.15,
            emissive: 0.0,
            hatch_period: 0.0,
        },
    );
    dl.fill(
        Rect::new(
            stage.x + LENS_CORNER_RADIUS_PX,
            stage.y + 1.0,
            (stage.w - LENS_CORNER_RADIUS_PX * 2.0).max(1.0),
            1.0,
        ),
        theme.starfield.glass_highlight,
    );

    let (header, body) = lens_header_and_body_rects(stage, ui);
    chrome::draw_lens_header(dl, header, lens, accent, anchors, ui, theme);
    dl.fill(
        Rect::new(
            stage.x + 14.0,
            header.bottom() - 1.0,
            (stage.w - 28.0).max(1.0),
            1.0,
        ),
        theme.border.hairline.with_alpha(0.45),
    );

    if body.is_empty() {
        return stage.center();
    }

    match &lens.body {
        LensBodyView::ConductorOrbit(v) => {
            conductor_orbit::draw_conductor_orbit_lens(dl, body, v, accent, anchors, ui, theme)
        }
        LensBodyView::PhraseBloom(v) => {
            phrase_bloom::draw_phrase_bloom_lens(dl, body, v, accent, anchors, ui, theme)
        }
        LensBodyView::WaveformSlice(v) => {
            sampler_slice::draw_waveform_slice_lens(dl, body, v, accent, anchors, ui, theme)
        }
        LensBodyView::PolyrhythmMatrix(v) => {
            rhythm_transform::draw_polyrhythm_matrix_lens(dl, body, v, accent, anchors, ui, theme)
        }
        LensBodyView::BodeEq(v) => {
            dsp_stage::draw_bode_eq_lens(dl, body, v, accent, anchors, ui, theme)
        }
        LensBodyView::AdsrCurve(v) => {
            dsp_stage::draw_adsr_curve_lens(dl, body, v, accent, anchors, ui, theme)
        }
        LensBodyView::Oscilloscope(v) => {
            dsp_stage::draw_oscilloscope_lens(dl, body, v, accent, anchors, ui, theme)
        }
        LensBodyView::TransferGr(v) => {
            dsp_stage::draw_transfer_gr_lens(dl, body, v, accent, anchors, ui, theme)
        }
        LensBodyView::SpaceTapModal(v) => {
            dsp_stage::draw_space_tap_modal_lens(dl, body, v, accent, anchors, ui, theme)
        }
        LensBodyView::TransformDiff(v) => {
            rhythm_transform::draw_transform_diff_lens(dl, body, v, accent, anchors, ui, theme)
        }
        LensBodyView::SoundstageMacro(v) => {
            mix_confluence::draw_soundstage_macro_lens(dl, body, v, accent, anchors, ui, theme)
        }
    }
}

/// Render floating Lens overlays (`f`-Flash handle badges inside `stage` and Corner Moon `[1]..[4]`
/// badges in `workspace`).
pub fn draw_lens_float_layer(
    dl: &mut DisplayList,
    workspace: Rect,
    stage: Rect,
    lens: &LensView,
    anchors: &LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) {
    if lens.flash_badges.is_empty() {
        return;
    }
    dl.with_clip(stage, |dl| {
        chrome::draw_lens_flash_overlay(dl, stage, &lens.flash_badges, anchors, ui, theme);
    });
    chrome::draw_corner_moon_flash_badges(dl, workspace, &lens.flash_badges, ui, theme);
}

/// Render the active Full-Stage Graphic Lens inside `workspace`, returning its exact
/// element-scoped `[x, y]` anchor for contextual radials opened inside the Lens.
pub fn draw_full_stage_lens(
    dl: &mut DisplayList,
    workspace: Rect,
    lens: &LensView,
    ribbon_visible: bool,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    if workspace.is_empty() {
        return workspace.center();
    }

    dl.fill(workspace, theme.starfield.lens_scrim);
    dl.push_hit(HitTarget::LensStage, HitShape::Rect(workspace));

    let stage = lens_stage_rect(workspace, ribbon_visible, ui);
    if stage.is_empty() {
        return workspace.center();
    }

    let accent = lens_kind_accent(lens.kind, theme);
    let mut anchors = LensAnchorRegistry::default();

    let default_focal = dl.with_clip(stage, |dl| {
        draw_lens_canvas(dl, stage, lens, accent, &mut anchors, ui, theme)
    });
    draw_lens_float_layer(dl, workspace, stage, lens, &anchors, ui, theme);

    if let Some((LENS_HANDLE_CORNER_MOON, q)) = lens.active_radial_target {
        if let Some(&corner) = MoonCorner::ALL.get(q as usize) {
            return corner_moon_rect(workspace, corner, true, ui).center();
        }
    }
    let is_full_stage_dsp = matches!(
        lens.kind,
        LensKind::BodeEq
            | LensKind::AdsrCurve
            | LensKind::Oscilloscope
            | LensKind::TransferGr
            | LensKind::SpaceTapModal
    );
    if let Some(target) = lens.active_radial_target {
        if !(is_full_stage_dsp && target.0 == LENS_HANDLE_PARAM_ROW) {
            if let Some((_, center)) = anchors.get(target) {
                return center;
            }
        }
    }
    default_focal
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::arrangement_ribbon::arrangement_ribbon_rect;
    use cadence_app::view::prelude::FontFamily;
    use cadence_app::view::LensFlashBadgeView;

    #[test]
    fn lens_stage_never_overlaps_tucked_corner_moons_or_arrangement_ribbon() {
        for (w, h) in [(800.0, 520.0), (1440.0, 900.0), (2560.0, 1440.0)] {
            let vp = Rect::new(0.0, 0.0, w, h);
            let ws = Rect::new(0.0, 36.0, w, h - 62.0);
            let ui = UiMetrics::for_family(vp, 1.0, FontFamily::default());
            let stage = lens_stage_rect(ws, true, &ui);
            let ribbon = arrangement_ribbon_rect(ws, true, &ui);
            assert!(!stage.is_empty());
            assert!(
                stage.intersect(ribbon).is_empty(),
                "lens stage overlaps ribbon at {w}x{h}: stage={stage:?} ribbon={ribbon:?}"
            );
            for corner in MoonCorner::ALL {
                let moon = corner_moon_rect(ws, corner, true, &ui);
                assert!(
                    stage.intersect(moon).is_empty(),
                    "lens stage overlaps tucked {corner:?} moon at {w}x{h}: stage={stage:?} moon={moon:?}"
                );
            }
        }
    }

    #[test]
    fn lens_anchor_registry_resolves_exact_element_centers_and_flash_overlay() {
        let mut reg = LensAnchorRegistry::default();
        let med = [420.0, 310.0];
        let ins_rect = Rect::new(610.0, 280.0, 118.0, 20.0);
        reg.record_circle(LENS_HANDLE_BUS_STRIP, 1, med, 23.0);
        reg.record_rect(LENS_HANDLE_BUS_INSERT, 8, ins_rect);

        assert_eq!(
            reg.get((LENS_HANDLE_BUS_STRIP, 1)).map(|(_, c)| c),
            Some(med)
        );
        assert_eq!(
            reg.get((LENS_HANDLE_BUS_INSERT, 8)).map(|(_, c)| c),
            Some(ins_rect.center())
        );

        let vp = Rect::new(0.0, 0.0, 1440.0, 900.0);
        let stage = Rect::new(140.0, 90.0, 1160.0, 700.0);
        let ui = UiMetrics::for_family(vp, 1.0, FontFamily::default());
        let theme = Theme::cadence_dark();
        let mut dl = DisplayList::new(1440.0, 900.0, 1.0);
        let badges = vec![
            LensFlashBadgeView {
                tag: "sa".to_string(),
                label: "Synth Bus".to_string(),
                target_kind: LENS_HANDLE_BUS_STRIP,
                target_index: 1,
                prefix_matched: true,
            },
            LensFlashBadgeView {
                tag: "d".to_string(),
                label: "Synth Duck".to_string(),
                target_kind: LENS_HANDLE_BUS_INSERT,
                target_index: 8,
                prefix_matched: false,
            },
        ];
        let before =
            dl.base.commands.len() + dl.base_float.commands.len() + dl.overlay.commands.len();
        chrome::draw_lens_flash_overlay(&mut dl, stage, &badges, &reg, &ui, &theme);
        let after =
            dl.base.commands.len() + dl.base_float.commands.len() + dl.overlay.commands.len();
        assert!(
            after > before,
            "flash overlay must emit tag badge draw commands"
        );
        assert!(dl.first_missing_glyph().is_none());
    }
}
