//! User settings and live timing.
use super::sheet::{
    draw_entry, draw_footer_hints, draw_property_rows, footer_hints_height, OverlaySheet,
    PropertyRow,
};
use crate::display::{trim_path_tail, DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use cadence_app::view::SettingsView;

pub(super) fn draw_settings(dl: &mut DisplayList, rect: Rect, view: &SettingsView, theme: &Theme) {
    let title = if view.dirty {
        "SETTINGS & LIVE TIMING · Unsaved"
    } else {
        "SETTINGS & LIVE TIMING"
    };
    let sheet = OverlaySheet::open(dl, rect, title, theme.accent.focus, theme);
    let (body, hint_rect) = sheet
        .body
        .split_bottom(footer_hints_height(&view.hints, theme));
    let (body, footer) = body.split_bottom(theme.space.pill_h);
    let body = if let Some((prompt, buf)) = &view.editing_prompt {
        let (body, entry) = body.split_bottom(theme.space.row_h + theme.space.sm);
        draw_entry(dl, entry, prompt, buf, theme);
        body
    } else {
        body
    };
    let rows: Vec<_> = view
        .rows
        .iter()
        .map(|r| PropertyRow {
            group: r.group,
            label: &r.label,
            detail: &r.detail,
            value: &r.value,
            path: r.value_is_path,
            selected: r.selected,
        })
        .collect();
    draw_property_rows(
        dl,
        body,
        &rows,
        view.scroll_offset,
        view.editing_prompt.is_some(),
        theme,
    );
    let (path, position) = footer.split_right(theme.scale_px(64.));
    let font = theme.font.caption;
    let prefix = "Config file: ";
    let limit = theme.fit_chars(path.w, font).saturating_sub(prefix.len());
    dl.text(
        path,
        format!("{prefix}{}", trim_path_tail(&view.config_path, limit)),
        font,
        false,
        theme.text.muted,
        TextAlign::Left,
    );
    dl.text(
        position,
        format!("{}/{}", view.cursor + 1, view.rows.len().max(1)),
        font,
        false,
        theme.text.muted,
        TextAlign::Right,
    );
    draw_footer_hints(dl, hint_rect, &view.hints, theme);
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::{SettingsRowView, SettingsView};

    #[test]
    fn settings_tail_truncates_directory_rows_and_config_path() {
        let theme = Theme::cadence_dark();
        let rect = Rect::new(20.0, 20.0, 560.0, 420.0);
        let view = SettingsView {
            rows: vec![SettingsRowView {
                group: "ASSET DIRECTORIES",
                label: "↪ Sample Dir".into(),
                value: "/Users/studio/Music/Production/DrumMachines/Roland-TR-909/Kicks".into(),
                value_is_path: true,
                detail: "Samples and kits available to the browser".into(),
                selected: true,
            }],
            cursor: 0,
            scroll_offset: None,
            dirty: false,
            config_path: "/Users/studio/Library/Application Support/dev.cadence.studio/profiles/live/config.json".into(),
            editing_prompt: None,
            hints: Vec::new(),
        };
        let mut dl = DisplayList::new(600.0, 460.0, 1.0);
        dl.begin_overlay();
        draw_settings(&mut dl, rect, &view, &theme);
        assert_eq!(dl.current_clip(), dl.viewport);

        let dir_val = dl
            .overlay
            .texts
            .iter()
            .find(|t| t.text.contains("Roland-TR-909/Kicks"))
            .expect("directory value must preserve trailing folder");
        assert!(
            dir_val.text.starts_with("…/"),
            "expected tail-truncated dir value, got: {}",
            dir_val.text
        );

        let cfg = dl
            .overlay
            .texts
            .iter()
            .find(|t| t.text.contains("config.json"))
            .expect("config path must preserve config.json filename");
        assert!(
            cfg.text.starts_with("Config file: …/"),
            "expected tail-truncated config path, got: {}",
            cfg.text
        );
    }
}
