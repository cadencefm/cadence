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

pub use hud::{draw_jam_hud, draw_lane_layer_hud};

use crate::display::{DisplayList, Rect, TextAlign};
use crate::theme::{Color, Theme};
use cadence_app::view::OverlayView;

pub fn draw_overlay(dl: &mut DisplayList, viewport: Rect, overlay: &OverlayView, theme: &Theme) {
    match overlay {
        OverlayView::PrefixMenu { title, items } => {
            hud::draw_prefix_menu(dl, viewport, title, items, theme);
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
    dl.fill(viewport, theme.surface.overlay_scrim);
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

pub(super) fn overlay_frame(
    dl: &mut DisplayList,
    rect: Rect,
    title: &str,
    accent: Color,
    theme: &Theme,
) -> Rect {
    dl.panel(
        rect,
        theme.surface.overlay,
        accent,
        theme.radii.panel,
        1.5,
        theme.glow.focus_border,
    );
    let (hdr, body) = rect.inset(1.5, 1.5).split_top(28.0);
    dl.fill(hdr, accent.with_alpha(0.14));
    dl.fill(
        Rect::new(hdr.x, hdr.bottom() - 1.0, hdr.w, 1.0),
        theme.border.hairline,
    );
    dl.text(
        hdr.inset(12.0, 0.0),
        title,
        theme.font.body,
        true,
        accent,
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
    Row(&'a T),
}

/// Lay out a grouped vertical list of 42px rows (46px stride) with 18px group headers and compute
/// a clamped scroll offset that keeps the selected row and its group header inside `viewport_h`.
pub(super) fn layout_grouped_rows<'a, T>(
    rows: &'a [T],
    top_pad: f32,
    viewport_h: f32,
    group_of: impl Fn(&T) -> &'static str,
    selected_of: impl Fn(&T) -> bool,
) -> (Vec<(f32, f32, GroupedListItem<'a, T>)>, f32) {
    let mut items = Vec::with_capacity(rows.len() + 6);
    let mut cursor_y = top_pad;
    let mut selected_top = 0.0_f32;
    let mut selected_bottom = 44.0_f32;
    let mut last_group = "";
    for row in rows {
        let mut group_top = cursor_y;
        let group = group_of(row);
        if group != last_group {
            if !last_group.is_empty() {
                cursor_y += 6.0;
            }
            group_top = cursor_y;
            items.push((cursor_y, 18.0, GroupedListItem::Header(group)));
            cursor_y += 18.0;
            last_group = group;
        }
        if selected_of(row) {
            selected_top = group_top;
            selected_bottom = cursor_y + 42.0;
        }
        items.push((cursor_y, 42.0, GroupedListItem::Row(row)));
        cursor_y += 46.0;
    }
    let max_scroll = (cursor_y - viewport_h).max(0.0);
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
    (items, scroll_y)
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
        draw_overlay(&mut dl, viewport, &OverlayView::Authoring(draft), &theme);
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
            &OverlayView::Picker(picker),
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
