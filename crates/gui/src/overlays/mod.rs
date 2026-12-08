//! Modal overlays and floating performance HUDs: Sample Browser (with GPU waveform preview),
//! Authoring/Workflow draft forms, ValueInput, Picker, Event Provenance, Confirm, Help,
//! Settings, File Hub, Inspect/Assets, Tutorial, WhichKey Prefix Menus, Jam HUD, and Lane Layer HUD.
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
            browser::draw_browser(dl, centered(viewport, 920.0, 560.0), browser, theme);
        }
        OverlayView::PresetBrowser(pb) => {
            draw_scrim(dl, viewport, theme);
            preset_browser::draw_preset_browser(dl, centered(viewport, 920.0, 560.0), pb, theme);
        }
        OverlayView::GrooveBrowser(gb) => {
            draw_scrim(dl, viewport, theme);
            groove_browser::draw_groove_browser(dl, centered(viewport, 920.0, 560.0), gb, theme);
        }
        OverlayView::SongProperties(sp) => {
            draw_scrim(dl, viewport, theme);
            song_props::draw_song_properties(dl, centered(viewport, 840.0, 624.0), sp, theme);
        }
        OverlayView::Palette(pal) => {
            draw_scrim(dl, viewport, theme);
            palette::draw_palette(dl, centered(viewport, 780.0, 510.0), pal, theme);
        }
        OverlayView::Authoring(draft) => {
            draw_scrim(dl, viewport, theme);
            authoring::draw_authoring(dl, centered(viewport, 780.0, 440.0), draft, theme);
        }
        OverlayView::ValueInput(input) => {
            draw_scrim(dl, viewport, theme);
            authoring::draw_value_input(dl, centered(viewport, 540.0, 248.0), input, theme);
        }
        OverlayView::Picker(picker) => {
            draw_scrim(dl, viewport, theme);
            browser::draw_picker(dl, centered(viewport, 640.0, 420.0), picker, theme);
        }
        OverlayView::EventInspection(insp) => {
            draw_scrim(dl, viewport, theme);
            hud::draw_event_inspection(dl, centered(viewport, 740.0, 420.0), insp, theme);
        }
        OverlayView::Confirm { title, message } => {
            draw_scrim(dl, viewport, theme);
            authoring::draw_confirm(dl, centered(viewport, 520.0, 150.0), title, message, theme);
        }
        OverlayView::Help(help) => {
            draw_scrim(dl, viewport, theme);
            help::draw_help(dl, centered(viewport, 1120.0, 590.0), help, theme);
        }
        OverlayView::Settings(settings) => {
            draw_scrim(dl, viewport, theme);
            settings::draw_settings(dl, centered(viewport, 760.0, 540.0), settings, theme);
        }
        OverlayView::FileHub(hub) => {
            draw_scrim(dl, viewport, theme);
            file_hub::draw_file_hub(dl, centered(viewport, 1020.0, 610.0), hub, theme);
        }
        OverlayView::Inspect {
            title,
            lines,
            scroll,
        } => {
            draw_scrim(dl, viewport, theme);
            hud::draw_inspect(
                dl,
                centered(viewport, 820.0, 540.0),
                title,
                lines,
                *scroll,
                theme,
            );
        }
        OverlayView::Tutorial {
            step,
            total,
            title,
            body,
            command,
        } => {
            draw_scrim(dl, viewport, theme);
            hud::draw_tutorial(
                dl,
                centered(viewport, 680.0, 280.0),
                &hud::TutorialView {
                    step: *step,
                    total: *total,
                    title,
                    body,
                    command,
                },
                theme,
            );
        }
    }
}

pub(super) fn draw_scrim(dl: &mut DisplayList, viewport: Rect, theme: &Theme) {
    dl.fill(viewport, theme.scrim(1.0));
    dl.push_hit_rect(viewport, HitTarget::Overlay(OverlayHit::Backdrop));
}

pub(super) fn centered(viewport: Rect, max_w: f32, max_h: f32) -> Rect {
    let w = max_w.min((viewport.w - 48.0).max(260.0));
    let h = max_h.min((viewport.h - 64.0).max(120.0));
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

/// Clamp an explicit scroll offset so the last page stays pinned cleanly to the bottom.
pub(super) fn scroll_window_clamped(scroll: usize, total: usize, visible: usize) -> usize {
    scroll.min(total.saturating_sub(visible))
}

/// Entry laid out by [`layout_grouped_rows`] for grouped vertical lists (`Settings`, `Song Properties`).
pub(super) enum GroupedListItem<'a, T> {
    Header(&'static str),
    Row(usize, &'a T),
}

/// Laid-out grouped vertical list with clamped scroll offset and total content height.
pub(super) struct GroupedListLayout<'a, T> {
    pub items: Vec<(f32, f32, GroupedListItem<'a, T>)>,
    pub scroll_y: f32,
    pub content_h: f32,
}

/// Lay out a grouped vertical list of `ui_scale`-calibrated rows and group headers and compute
/// a clamped scroll offset and total content height that keeps the selected row and its group
/// header inside `viewport_h`.
pub(super) fn layout_grouped_rows<'a, T>(
    rows: &'a [T],
    top_pad: f32,
    viewport_h: f32,
    ui_scale: f32,
    group_of: impl Fn(&T) -> &'static str,
    selected_of: impl Fn(&T) -> bool,
) -> GroupedListLayout<'a, T> {
    let s = crate::metrics::sanitize_ui_scale(ui_scale);
    let group_gap = (6.0 * s).round().max(4.0);
    let header_h = (18.0 * s).round().max(16.0);
    let row_h = (42.0 * s).round().max(36.0);
    let row_stride = row_h + (4.0 * s).round().max(3.0);

    let mut items = Vec::with_capacity(rows.len() + 6);
    let mut cursor_y = top_pad;
    let mut selected_top = 0.0_f32;
    let mut selected_bottom = row_stride;
    let mut last_group = "";
    for (row_idx, row) in rows.iter().enumerate() {
        let mut group_top = cursor_y;
        let group = group_of(row);
        if group != last_group {
            if !last_group.is_empty() {
                cursor_y += group_gap;
            }
            group_top = cursor_y;
            items.push((cursor_y, header_h, GroupedListItem::Header(group)));
            cursor_y += header_h;
            last_group = group;
        }
        if selected_of(row) {
            selected_top = group_top;
            selected_bottom = cursor_y + row_h;
        }
        items.push((cursor_y, row_h, GroupedListItem::Row(row_idx, row)));
        cursor_y += row_stride;
    }
    let content_h = cursor_y;
    let max_scroll = (content_h - viewport_h).max(0.0);
    let scroll_y = if max_scroll <= 0.0 {
        0.0
    } else {
        let desired =
            ((selected_top + selected_bottom) * 0.5 - viewport_h * 0.5).clamp(0.0, max_scroll);
        if selected_bottom - desired > viewport_h {
            (selected_bottom - viewport_h + 4.0).clamp(0.0, max_scroll)
        } else if selected_top < desired {
            selected_top.clamp(0.0, max_scroll)
        } else {
            desired
        }
    };
    GroupedListLayout {
        items,
        scroll_y,
        content_h,
    }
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
            fields,
            preview: vec!["Preview".into()],
            summary: "Summary".into(),
            error: None,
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

    fn relative_luminance(c: Color) -> f32 {
        let [r, g, b, _] = c.to_linear();
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    fn contrast_ratio(a: Color, b: Color) -> f32 {
        let l1 = relative_luminance(a);
        let l2 = relative_luminance(b);
        (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
    }

    #[test]
    fn overlay_selected_and_active_row_tints_maintain_high_contrast_across_all_themes() {
        for theme in [
            Theme::cadence_dark(),
            Theme::midnight_neon(),
            Theme::studio_light(),
        ] {
            let selection_bg = theme.surface.selection;
            let focus_tint = theme.surface.recessed.mix(theme.accent.focus, 0.22);
            let edit_tint = theme.surface.recessed.mix(theme.accent.edit, 0.22);
            let action_tint = theme.surface.recessed.mix(theme.accent.playhead, 0.20);
            for (name, bg) in [
                ("selection", selection_bg),
                ("focus_tint", focus_tint),
                ("edit_tint", edit_tint),
                ("action_tint", action_tint),
            ] {
                let primary_cr = contrast_ratio(theme.text.primary, bg);
                assert!(
                    primary_cr >= 7.0,
                    "{} {name}: primary text contrast too low ({primary_cr:.2})",
                    theme.name
                );
                let secondary_cr = contrast_ratio(theme.text.secondary, bg);
                assert!(
                    secondary_cr >= 4.5,
                    "{} {name}: secondary text contrast too low ({secondary_cr:.2})",
                    theme.name
                );
            }
        }
    }
}
