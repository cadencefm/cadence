//! Instrument Preset Browser (`P` on Instrument deck) GPU modal overlay composing the
//! shared `draw_split_preview_browser` shell with a Rack patch inspector.
use super::split_browser::{draw_split_preview_browser, SplitBrowserRowSpec, SplitBrowserSpec};
use crate::display::{trim_label, DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use cadence_app::PresetBrowserView;

pub(super) fn draw_preset_browser(
    dl: &mut DisplayList,
    rect: Rect,
    view: &PresetBrowserView,
    theme: &Theme,
) {
    let title = format!(
        "INSTRUMENT PRESETS  ·  {}  [{}]",
        view.instrument_name, view.engine_label
    );
    let scope_lbl = if view.active_category == "All" || view.active_category.is_empty() {
        view.engine_label
    } else {
        view.active_category
    };
    let count_text = format!("{}/{} {scope_lbl}", view.items.len(), view.total_count);
    let empty_message = if view.query.is_empty() {
        if view.active_category == "All" || view.active_category.is_empty() {
            format!(
                "No {} presets found in configured preset dirs",
                view.engine_label
            )
        } else {
            format!(
                "No {} presets in '{}' category · h/l switches category",
                view.engine_label, view.active_category
            )
        }
    } else {
        format!(
            "No {} presets match '/{}' in '{}'",
            view.engine_label, view.query, view.active_category
        )
    };
    let rows: Vec<SplitBrowserRowSpec<'_>> = view
        .items
        .iter()
        .map(|item| SplitBrowserRowSpec {
            category: &item.category,
            category_accent: theme.accent.routing,
            category_w: 78.0,
            name: &item.name,
            name_ratio: 0.42,
            name_min_w: 110.0,
            name_max_w: 190.0,
            summary: &item.summary,
            is_original: item.is_original,
            selected: item.selected,
        })
        .collect();

    let spec = SplitBrowserSpec {
        title: &title,
        searching: view.searching,
        query: &view.query,
        live_preview_name: view.live_preview_name.as_deref(),
        original_status_text: "● ORIGINAL PATCH  (j/k previews live · zero undo until Enter)",
        count_text: &count_text,
        count_min_w: 84.0,
        count_max_w: 196.0,
        categories: &view.categories,
        search_placeholder: "/ filter presets by name, category, or sound…",
        empty_message: &empty_message,
        cursor: view.cursor,
        rows: &rows,
        inspector_ratio: 0.39,
        inspector_min_w: 240.0,
        inspector_max_w: 360.0,
        preview_error: view.preview_error.as_deref(),
        footer_searching:
            "type filter  ·  ↑/↓ preview  ·  Enter apply filter  ·  Ctrl+u clear  ·  Esc cancel search",
        footer_filtered:
            "j/k preview  ·  h/l category  ·  s save  ·  R reload  ·  A audition  ·  Enter load  ·  Esc clear filter",
        footer_normal:
            "j/k preview  ·  h/l category  ·  s save  ·  R reload  ·  A audition  ·  Space play  ·  / filter  ·  Enter load  ·  Esc restore",
    };

    let cw = theme.char_width(theme.font.small);
    draw_split_preview_browser(dl, rect, &spec, theme, |dl, insp_inner| {
        if let Some(sel) = view.items.get(view.cursor) {
            dl.text(
                Rect::new(insp_inner.x, insp_inner.y, insp_inner.w, 20.0),
                sel.name.as_str(),
                theme.font.body,
                true,
                theme.accent.focus,
                TextAlign::Left,
            );
            dl.text(
                Rect::new(insp_inner.x, insp_inner.y + 22.0, insp_inner.w, 16.0),
                format!("{}  ·  {}", sel.category, view.engine_label),
                theme.font.small,
                false,
                theme.accent.routing,
                TextAlign::Left,
            );
            dl.fill(
                Rect::new(insp_inner.x, insp_inner.y + 42.0, insp_inner.w, 1.0),
                theme.border.hairline,
            );
            let max_chars = ((insp_inner.w - 4.0) / cw).max(10.0) as usize;
            let mut y = insp_inner.y + 50.0;
            for line in &view.selected_details {
                if y + 20.0 > insp_inner.bottom() - 36.0 {
                    break;
                }
                dl.text(
                    Rect::new(insp_inner.x, y, insp_inner.w, 20.0),
                    trim_label(line, max_chars),
                    theme.font.small,
                    false,
                    theme.text.secondary,
                    TextAlign::Left,
                );
                y += 22.0;
            }
        } else {
            dl.text(
                Rect::new(insp_inner.x, insp_inner.y, insp_inner.w, 20.0),
                "No preset selected",
                theme.font.small,
                false,
                theme.text.muted,
                TextAlign::Left,
            );
        }
    });
}
