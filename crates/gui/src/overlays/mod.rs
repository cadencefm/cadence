//! Modal overlays and floating performance HUDs: Capsule Radial Halo, Sample/Preset/Groove Browsers,
//! Song Properties, Action Palette, Authoring/Workflow draft forms, ValueInput, Picker,
//! Event Provenance, Confirm, Help, Settings, File Hub, Inspect/Assets, Jam HUD, and Lane Layer HUD.
mod authoring;
mod browser;
mod file_hub;
mod groove_browser;
mod help;
mod hud;
mod palette;
mod preset_browser;
mod settings;
mod song_props;
mod split_browser;

pub use hud::{draw_jam_hud, draw_lane_layer_hud};

use crate::display::{trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitTarget, OverlayHit};
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::layout_stack::CardShell;
use crate::widgets::radial_halo::draw_radial_halo;
use cadence_app::view::OverlayView;

/// Standard horizontal gutter width reserved for vertical scrollbars inside overflowing lists.
pub(crate) const SCROLLBAR_RESERVE_PX: f32 = 8.0;

/// Draw a crisp vertical scrollbar track and thumb along the right edge of `track_area`
/// whenever `total > visible`. Supports both discrete row windows and pixel-scroll viewports.
pub(crate) fn draw_vertical_scrollbar(
    dl: &mut DisplayList,
    track_area: Rect,
    offset: f32,
    visible: f32,
    total: f32,
    accent: Color,
    theme: &Theme,
) -> bool {
    if track_area.h < 14.0 || track_area.w < 4.0 {
        return false;
    }
    let track_w = 3.5;
    let track = Rect::new(
        (track_area.right() - track_w - 1.0).max(track_area.x),
        track_area.y + 2.0,
        track_w,
        (track_area.h - 4.0).max(8.0),
    );
    crate::widgets::primitives::draw_vertical_scrollbar_f32(
        dl,
        track,
        offset,
        visible,
        total,
        theme.dimmed(accent, 0.78),
        theme,
    )
}

/// Shared configuration for [`draw_search_bar`] across browser, palette, help, and file modals.
pub(super) struct SearchBarSpec<'a> {
    pub query: &'a str,
    pub searching: bool,
    pub prefix: &'a str,
    pub placeholder: &'a str,
    pub filter_suffix: Option<&'a str>,
    pub right_meta: Option<&'a str>,
    pub active_accent: Color,
    pub filter_accent: Color,
    pub body_font: bool,
    pub placeholder_when_empty_searching: bool,
}

/// Render a unified `/` or `>` modal search bar with 2-stop recessed depth, polarity-safe text
/// contrast, active caret, and optional right-aligned match counter.
pub(super) fn draw_search_bar(
    dl: &mut DisplayList,
    rect: Rect,
    spec: &SearchBarSpec<'_>,
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }
    let has_query = !spec.query.is_empty();
    let border_col = if spec.searching {
        theme.focus_ring(spec.active_accent)
    } else if has_query {
        theme.focus_ring(spec.filter_accent)
    } else {
        theme.border.subtle
    };
    let fill_top = if spec.searching {
        theme.tint_surface(spec.active_accent, 0.24)
    } else if has_query {
        theme.tint_surface(spec.filter_accent, 0.16)
    } else {
        theme.surface.recessed
    };
    let fill_bot = theme.surface.recessed;
    let radius = if spec.body_font {
        theme.radii.pill
    } else {
        theme.radii.badge
    };
    let emissive = if spec.searching {
        theme.glow.edit_border * 0.40
    } else if has_query {
        0.12
    } else {
        0.0
    };
    dl.quad_full(
        rect,
        QuadStyle::gradient(fill_top, fill_bot)
            .with_radius(radius)
            .with_border(border_col, if spec.searching { 1.4 } else { 1.0 })
            .with_emissive(emissive),
    );
    dl.push_hit_rect(rect, HitTarget::Overlay(OverlayHit::Search));

    let pad_x = if spec.body_font { 10.0 } else { 8.0 };
    let inner = rect.inset(pad_x, 0.0);
    let (text_rect, meta_rect) = if let Some(meta) = spec.right_meta {
        let meta_cw = theme.char_width(theme.font.small);
        let meta_w =
            (meta.chars().count() as f32 * meta_cw + 14.0).clamp(64.0, (inner.w * 0.42).max(64.0));
        let (l, r) = inner.split_right(meta_w);
        (
            Rect::new(l.x, l.y, (l.w - 6.0).max(0.0), l.h),
            Some((r, meta)),
        )
    } else {
        (inner, None)
    };

    let font_sz = if spec.body_font {
        theme.font.body
    } else {
        theme.font.small
    };
    let cw = theme.char_width(font_sz);
    let max_chars = ((text_rect.w - 2.0) / cw).floor().max(8.0) as usize;

    let (display, bold, text_col) = if spec.searching {
        if !has_query && spec.placeholder_when_empty_searching {
            (spec.placeholder.to_owned(), false, theme.text.muted)
        } else {
            let prefix_len = spec.prefix.chars().count();
            let trimmed_q = trim_label(spec.query, max_chars.saturating_sub(prefix_len + 1).max(4));
            (
                format!("{}{trimmed_q}▏", spec.prefix),
                true,
                theme.text.primary,
            )
        }
    } else if has_query {
        let full = match spec.filter_suffix {
            Some(suf) => format!("{}{}{suf}", spec.prefix, spec.query),
            None => format!("{}{}", spec.prefix, spec.query),
        };
        (trim_label(&full, max_chars), true, theme.text.primary)
    } else {
        (spec.placeholder.to_owned(), false, theme.text.muted)
    };

    dl.text(text_rect, display, font_sz, bold, text_col, TextAlign::Left);

    if let Some((mr, meta)) = meta_rect {
        let max_meta = (mr.w / theme.char_width(theme.font.small)).floor().max(4.0) as usize;
        dl.text(
            mr,
            trim_label(meta, max_meta),
            theme.font.small,
            true,
            theme.text.secondary,
            TextAlign::Right,
        );
    }
}

pub fn draw_overlay(
    dl: &mut DisplayList,
    viewport: Rect,
    focused_deck_rect: Option<Rect>,
    overlay: &OverlayView,
    ui: &UiMetrics,
    radial_bloom_t: f32,
    theme: &Theme,
) {
    match overlay {
        OverlayView::Radial(radial) => {
            draw_radial_halo(
                dl,
                viewport,
                focused_deck_rect,
                radial,
                ui,
                radial_bloom_t,
                theme,
            );
        }
        OverlayView::Browser(browser) => {
            draw_scrim(dl, viewport, theme);
            browser::draw_browser(dl, centered(viewport, 920.0, 560.0, theme), browser, theme);
        }
        OverlayView::PresetBrowser(pb) => {
            draw_scrim(dl, viewport, theme);
            preset_browser::draw_preset_browser(
                dl,
                centered(viewport, 920.0, 560.0, theme),
                pb,
                theme,
            );
        }
        OverlayView::GrooveBrowser(gb) => {
            draw_scrim(dl, viewport, theme);
            groove_browser::draw_groove_browser(
                dl,
                centered(viewport, 920.0, 560.0, theme),
                gb,
                theme,
            );
        }
        OverlayView::SongProperties(sp) => {
            draw_scrim(dl, viewport, theme);
            song_props::draw_song_properties(
                dl,
                centered(viewport, 840.0, 624.0, theme),
                sp,
                theme,
            );
        }
        OverlayView::Palette(pal) => {
            draw_scrim(dl, viewport, theme);
            palette::draw_palette(dl, centered(viewport, 780.0, 510.0, theme), pal, theme);
        }
        OverlayView::Authoring(draft) => {
            draw_scrim(dl, viewport, theme);
            authoring::draw_authoring(dl, centered(viewport, 780.0, 440.0, theme), draft, theme);
        }
        OverlayView::ValueInput(input) => {
            draw_scrim(dl, viewport, theme);
            authoring::draw_value_input(dl, centered(viewport, 540.0, 248.0, theme), input, theme);
        }
        OverlayView::Picker(picker) => {
            draw_scrim(dl, viewport, theme);
            browser::draw_picker(dl, centered(viewport, 640.0, 420.0, theme), picker, theme);
        }
        OverlayView::EventInspection(insp) => {
            draw_scrim(dl, viewport, theme);
            hud::draw_event_inspection(dl, centered(viewport, 740.0, 420.0, theme), insp, theme);
        }
        OverlayView::Confirm {
            title,
            message,
            confirm_label,
            save_label,
        } => {
            draw_scrim(dl, viewport, theme);
            authoring::draw_confirm(
                dl,
                centered(viewport, 560.0, 168.0, theme),
                title,
                message,
                confirm_label,
                *save_label,
                theme,
            );
        }
        OverlayView::Help(help) => {
            draw_scrim(dl, viewport, theme);
            help::draw_help(dl, centered(viewport, 1120.0, 590.0, theme), help, theme);
        }
        OverlayView::Settings(settings) => {
            draw_scrim(dl, viewport, theme);
            settings::draw_settings(dl, centered(viewport, 760.0, 540.0, theme), settings, theme);
        }
        OverlayView::FileHub(hub) => {
            draw_scrim(dl, viewport, theme);
            file_hub::draw_file_hub(dl, centered(viewport, 1020.0, 610.0, theme), hub, theme);
        }
        OverlayView::Inspect {
            title,
            lines,
            scroll,
            allow_sample_reload,
        } => {
            draw_scrim(dl, viewport, theme);
            hud::draw_inspect(
                dl,
                centered(viewport, 820.0, 540.0, theme),
                title,
                lines,
                *scroll,
                *allow_sample_reload,
                theme,
            );
        }
    }
}

pub(super) fn draw_scrim(dl: &mut DisplayList, viewport: Rect, theme: &Theme) {
    dl.fill(viewport, theme.scrim(1.0));
    dl.push_hit_rect(viewport, HitTarget::Overlay(OverlayHit::Backdrop));
}

pub(super) fn centered(viewport: Rect, base_w: f32, base_h: f32, theme: &Theme) -> Rect {
    let w = theme.scale_px(base_w).min((viewport.w - 32.0).max(260.0));
    let h = theme.scale_px(base_h).min((viewport.h - 48.0).max(120.0));
    Rect::new(
        viewport.x + (viewport.w - w) * 0.5,
        viewport.y + (viewport.h - h) * 0.5,
        w,
        h,
    )
}

/// Render a 2-stop floating glass modal sheet with soft backdrop shadow, top specular sheen,
/// tinted header ribbon, and title text, returning the padded content area.
pub(super) fn draw_modal_sheet(
    dl: &mut DisplayList,
    rect: Rect,
    title: &str,
    accent: Color,
    theme: &Theme,
) -> Rect {
    let mut shell = CardShell::stage_glass(theme.radii.panel + 1.0, 1.5, 1.5)
        .with_border(theme.focus_ring(accent));
    shell.opacity = 1.0;
    let frame_inner = shell.draw(dl, rect, theme);
    dl.push_hit_rect(rect, HitTarget::Overlay(OverlayHit::Card));
    let hdr_h = theme.scale_px(28.0).max(24.0);
    let (hdr, body) = frame_inner.split_top(hdr_h);
    dl.quad_full(
        hdr,
        QuadStyle::gradient(
            theme.translucent_tint(accent, 0.72),
            theme.translucent_tint(accent, 0.18),
        )
        .with_radius((theme.radii.panel - 0.5).max(2.0)),
    );
    dl.fill(
        Rect::new(hdr.x, hdr.bottom() - 1.0, hdr.w, 1.0),
        theme.border.hairline,
    );
    let title_rect = hdr.inset(12.0, 0.0);
    let max_title = (title_rect.w / theme.char_width(theme.font.body))
        .floor()
        .max(8.0) as usize;
    dl.text(
        title_rect,
        trim_label(title, max_title),
        theme.font.body,
        true,
        theme.focus_ring(accent),
        TextAlign::Left,
    );
    body.inset(12.0, 10.0)
}

pub(super) use crate::widgets::{
    layout_grouped_rows_with_scroll, GroupedListItem, GroupedListLayout,
};

/// Clamp an explicit scroll offset so the last page stays pinned cleanly to the bottom.
pub(super) fn scroll_window_clamped(scroll: usize, total: usize, visible: usize) -> usize {
    scroll.min(total.saturating_sub(visible))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::authoring::{DraftField, DraftFieldView, DraftInput, DraftView};
    use cadence_app::PickerView;

    #[test]
    fn draw_overlay_authoring_left_pane_scrolls_and_picker_centers_cursor() {
        let theme = Theme::cadence_dark();
        let viewport = Rect::new(0.0, 0.0, 1000.0, 360.0);

        let fields: Vec<DraftFieldView> = (0..14)
            .map(|i| DraftFieldView {
                label: format!("Field{i:02}"),
                value: format!("Val{i:02}"),
                active: i == 11,
            })
            .collect();
        let draft = DraftView {
            title: "PLACED LANE".into(),
            field: DraftField::Start,
            field_label: "Start bar".into(),
            input: DraftInput::Number,
            text: "1".into(),
            replace_on_type: true,
            query: String::new(),
            searching: false,
            candidates: Vec::new(),
            selected: None,
            scroll_offset: None,
            fields,
            preview: vec!["Preview".into()],
            summary: "Summary".into(),
            error: None,
            can_commit: true,
            hints: vec![("Enter", "accept")],
        };
        let mut dl = DisplayList::new(viewport.w, viewport.h, 1.0);
        dl.begin_overlay();
        let ui = UiMetrics::for_family(viewport, 1.0, cadence_app::view::FontFamily::IntelOneMono);
        draw_overlay(
            &mut dl,
            viewport,
            None,
            &OverlayView::Authoring(draft),
            &ui,
            1.0,
            &theme,
        );
        let auth_texts: Vec<&str> = dl.overlay.texts.iter().map(|t| t.text.as_str()).collect();
        assert!(
            auth_texts.iter().any(|t| t.contains("Field11")),
            "Active field #11 must be scrolled into view: {auth_texts:?}"
        );
        assert!(
            auth_texts
                .iter()
                .any(|t| t.contains("▲") && t.contains("12/14")),
            "Expected vertical scroll indicator (`▲ ... 12/14`) on left field list, got: {auth_texts:?}"
        );

        let picker = PickerView {
            title: "ROUTE CHANNEL".into(),
            filter: None,
            searching: false,
            cursor: 15,
            scroll_offset: None,
            audition: false,
            items: (0..24)
                .map(|i| (format!("Channel {i:02}"), "Group".into(), i == 15))
                .collect(),
        };
        let mut dl_p = DisplayList::new(1000.0, 420.0, 1.0);
        dl_p.begin_overlay();
        draw_overlay(
            &mut dl_p,
            Rect::new(0.0, 0.0, 1000.0, 420.0),
            None,
            &OverlayView::Picker(picker),
            &ui,
            1.0,
            &theme,
        );
        let pick_texts: Vec<&str> = dl_p.overlay.texts.iter().map(|t| t.text.as_str()).collect();
        assert!(
            pick_texts.contains(&"Channel 15")
                && pick_texts.contains(&"Channel 14")
                && pick_texts.contains(&"Channel 16"),
            "Picker scroll must center around cursor 15 (showing neighbors 14 & 16), got: {pick_texts:?}"
        );
        assert!(
            !pick_texts.contains(&"Channel 00"),
            "Picker must have scrolled past item 00"
        );
    }

    #[test]
    fn overlay_selected_and_active_row_tints_maintain_high_contrast_across_all_themes() {
        for theme in [
            Theme::cadence_dark(),
            Theme::midnight_neon(),
            Theme::studio_light(),
        ] {
            let selection_bg = theme.surface.selection;
            let focus_tint = theme.blend(theme.surface.recessed, theme.accent.focus, 0.22);
            let edit_tint = theme.blend(theme.surface.recessed, theme.accent.edit, 0.22);
            let action_tint = theme.blend(theme.surface.recessed, theme.accent.playhead, 0.20);
            for (name, bg) in [
                ("selection", selection_bg),
                ("focus_tint", focus_tint),
                ("edit_tint", edit_tint),
                ("action_tint", action_tint),
            ] {
                let primary_cr = Theme::contrast_ratio(theme.text.primary, bg);
                assert!(
                    primary_cr >= 7.0,
                    "{} {name}: primary text contrast too low ({primary_cr:.2})",
                    theme.name
                );
                let secondary_cr = Theme::contrast_ratio(theme.text.secondary, bg);
                assert!(
                    secondary_cr >= 4.5,
                    "{} {name}: secondary text contrast too low ({secondary_cr:.2})",
                    theme.name
                );
            }
        }
    }
}
