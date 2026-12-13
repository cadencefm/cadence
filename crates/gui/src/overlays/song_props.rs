//! Song conductor properties and inline title editing.
use super::sheet::{
    draw_entry, draw_footer_hints, draw_property_rows, footer_hints_height, OverlaySheet,
    PropertyRow,
};
use crate::display::{trim_label, DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use cadence_app::SongPropertiesView;

pub(super) fn draw_song_properties(
    dl: &mut DisplayList,
    rect: Rect,
    view: &SongPropertiesView,
    theme: &Theme,
) {
    let title = if view.dirty {
        "SONG PROPERTIES · Unsaved"
    } else {
        "SONG PROPERTIES"
    };
    let sheet = OverlaySheet::open(dl, rect, title, theme.accent.focus, theme);
    let (sheet_body, hint_rect) = sheet
        .body
        .split_bottom(footer_hints_height(&view.hints, theme));
    let (summary, body) = sheet_body.split_top(theme.space.row_h);
    let (summary, _) = summary.split_bottom(theme.space.xs);
    dl.panel(
        summary,
        theme.surface.recessed,
        theme.border.hairline,
        theme.radii.badge,
        theme.stroke.hairline,
        theme.glow.none,
    );
    let caption = summary.inset(theme.space.sm, 0.);
    dl.text(
        caption,
        trim_label(&view.summary, theme.fit_chars(caption.w, theme.font.small)),
        theme.font.small,
        true,
        theme.text.secondary,
        TextAlign::Left,
    );
    let body = if let Some(buf) = view.title_editing.as_deref() {
        let (body, entry) = body.split_bottom(theme.space.row_h + theme.space.sm);
        draw_entry(dl, entry, "Song title", buf, theme);
        body
    } else {
        body
    };
    let rows: Vec<_> = view
        .rows
        .iter()
        .map(|r| PropertyRow {
            group: r.group,
            label: r.label,
            detail: r.detail,
            value: &r.value,
            path: false,
            selected: r.selected,
        })
        .collect();
    draw_property_rows(
        dl,
        body,
        &rows,
        view.scroll_offset,
        view.title_editing.is_some(),
        theme,
    );
    draw_footer_hints(dl, hint_rect, &view.hints, theme);
}
