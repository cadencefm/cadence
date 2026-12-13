//! Sample Browser (`Cmd/Ctrl+Shift+B`, with GPU waveform preview) and Picker modal overlays.
use super::{
    draw_search_bar,
    sheet::{draw_browser_actions, draw_footer_hints, footer_hints_height, SheetRows},
    OverlaySheet, SearchBarSpec,
};
use crate::display::{trim_label, trim_path_tail, DisplayList, Rect, TextAlign};
use crate::hit::{HitTarget, OverlayHit};
use crate::theme::Theme;
use cadence_app::{BrowserView, PickerView};

pub(super) fn draw_picker(dl: &mut DisplayList, rect: Rect, picker: &PickerView, theme: &Theme) {
    let inner = OverlaySheet::open(dl, rect, &picker.title, theme.accent.focus, theme).body;
    dl.with_clip(inner, |dl| {
        let (filter_row, rest) = inner.split_top(theme.space.row_h);
        let (rest, hint_rect) = rest.split_bottom(footer_hints_height(&picker.hints, theme));
        let list_area = rest.inset(0., theme.space.xs);
        draw_search_bar(
            dl,
            filter_row,
            &SearchBarSpec {
                query: picker.filter.as_deref().unwrap_or(""),
                searching: picker.searching,
                prefix: "/",
                placeholder: "Filter…",
                filter_suffix: None,
                right_meta: None,
                active_accent: theme.accent.edit,
                filter_accent: theme.accent.focus,
                body_font: false,
                placeholder_when_empty_searching: false,
            },
            theme,
        );

        let rows = SheetRows::new(
            list_area,
            picker.items.len(),
            picker.cursor,
            picker.scroll_offset,
            theme.space.row_h,
            theme,
        );
        if picker.items.is_empty() {
            let empty_msg = match &picker.filter {
                Some(f) if !f.is_empty() => format!("No matches for '/{f}'"),
                _ => "No choices available".into(),
            };
            dl.text(
                Rect::new(
                    list_area.x + 8.0,
                    list_area.y + 12.0,
                    list_area.w - 16.0,
                    24.0,
                ),
                empty_msg,
                theme.font.small,
                false,
                theme.text.muted,
                TextAlign::Left,
            );
        }
        let cw = theme.char_width(theme.font.small);
        for (idx, (name, detail, current)) in picker
            .items
            .iter()
            .enumerate()
            .skip(rows.first)
            .take(rows.visible)
        {
            let r = rows.row(idx);
            dl.push_hit_rect(r, HitTarget::Overlay(OverlayHit::Row(idx)));
            let sel = idx == picker.cursor;
            let (row_bg, row_border, row_fg) = theme.row_colors(sel, false);
            if sel {
                dl.panel(
                    r,
                    row_bg,
                    row_border,
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.subtle,
                );
            }
            if idx < 10 {
                let hotkey = if idx == 9 {
                    "0".to_string()
                } else {
                    format!("{}", idx + 1)
                };
                dl.text(
                    Rect::new(r.x + 6.0, r.y, 20.0, r.h),
                    hotkey,
                    theme.font.small,
                    true,
                    theme.accent.warning_key,
                    TextAlign::Left,
                );
            }
            let name_w = (r.w * 0.56).max(80.0);
            let detail_x = r.x + 28.0 + name_w + 6.0;
            let detail_w = (r.right() - detail_x - 26.0).max(40.0);
            dl.text(
                Rect::new(r.x + 28.0, r.y, name_w, r.h),
                trim_label(name.as_str(), (name_w / cw).max(8.0) as usize),
                theme.font.small,
                sel,
                if sel { row_fg } else { theme.text.primary },
                TextAlign::Left,
            );
            dl.text(
                Rect::new(detail_x, r.y, detail_w, r.h),
                trim_label(detail.as_str(), (detail_w / cw).max(6.0) as usize),
                theme.font.small,
                false,
                if sel {
                    theme.text.secondary
                } else {
                    theme.text.muted
                },
                TextAlign::Left,
            );
            if *current {
                dl.text(
                    Rect::new(r.right() - 24.0, r.y, 20.0, r.h),
                    "●",
                    theme.font.small,
                    true,
                    theme.accent.playhead,
                    TextAlign::Right,
                );
            }
        }
        rows.draw_scrollbar(dl, theme);
        draw_footer_hints(dl, hint_rect, &picker.hints, theme);
    });
}

pub(super) fn draw_browser(dl: &mut DisplayList, rect: Rect, browser: &BrowserView, theme: &Theme) {
    let inner = OverlaySheet::open(dl, rect, &browser.title, theme.accent.focus, theme).body;
    dl.with_clip(inner, |dl| {
        let (top, rest) = inner.split_top(theme.space.row_h * 2.);
        let (rest, hint_rect) = rest.split_bottom(footer_hints_height(&browser.hints, theme));
        let (body, bottom) = rest.split_bottom(theme.space.row_h);

        let cw = theme.char_width(theme.font.small);
        let max_dest = (top.w / cw).floor().max(12.0) as usize;
        dl.text(
            top.split_top(theme.space.row_h).0,
            trim_label(browser.destination.as_str(), max_dest),
            theme.font.small,
            true,
            theme.accent.warning_key,
            TextAlign::Left,
        );
        let search_rect = top.split_top(theme.space.row_h).1;
        let count_meta = format!("{} / {} files", browser.filtered, browser.total);
        draw_search_bar(
            dl,
            search_rect,
            &SearchBarSpec {
                query: &browser.query,
                searching: browser.searching,
                prefix: "/",
                placeholder: "Filter…",
                filter_suffix: None,
                right_meta: Some(&count_meta),
                active_accent: theme.accent.edit,
                filter_accent: theme.accent.focus,
                body_font: false,
                placeholder_when_empty_searching: false,
            },
            theme,
        );

        let (list_inner, prev_rect) =
            OverlaySheet::split(body.inset(0., theme.space.gap), 0.5, 240., 560., theme);
        dl.panel(
            list_inner,
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.pill,
            theme.stroke.hairline,
            theme.glow.none,
        );
        dl.with_clip(list_inner, |dl| {
            let selected = browser
                .entries
                .iter()
                .position(|entry| entry.selected)
                .unwrap_or(0);
            let rows = SheetRows::new(
                list_inner.inset(theme.space.xs, theme.space.xs),
                browser.entries.len(),
                selected,
                browser.scroll_offset,
                theme.space.pill_h + theme.space.xs,
                theme,
            );
            for (i, entry) in browser
                .entries
                .iter()
                .enumerate()
                .skip(rows.first)
                .take(rows.visible)
            {
                let r = rows.row(i);
                dl.push_hit_rect(r, HitTarget::Overlay(OverlayHit::Row(entry.index)));
                let (row_bg, row_border, row_fg) = theme.row_colors(entry.selected, false);
                if entry.selected {
                    dl.panel(
                        r,
                        row_bg,
                        row_border,
                        theme.radii.badge,
                        theme.stroke.hairline,
                        theme.glow.subtle,
                    );
                }
                let max_c = ((r.w - 12.0) / cw) as usize;
                let prefix = if entry.selected { "› " } else { "  " };
                let label_text = if max_c > 2 {
                    format!("{prefix}{}", trim_path_tail(&entry.label, max_c - 2))
                } else {
                    trim_path_tail(&entry.label, max_c)
                };
                dl.text(
                    r.inset(6.0, 0.0),
                    label_text,
                    theme.font.small,
                    entry.selected,
                    if entry.selected {
                        row_fg
                    } else {
                        theme.text.primary
                    },
                    TextAlign::Left,
                );
            }
            rows.draw_scrollbar(dl, theme);
        });

        // GPU waveform preview pane on right.
        dl.panel(
            prev_rect,
            theme.surface.recessed,
            theme.border.hairline,
            theme.radii.pill,
            theme.stroke.hairline,
            theme.glow.none,
        );
        let pin = prev_rect.inset(10.0, 8.0);
        dl.with_clip(pin, |dl| {
            if let Some(sample) = &browser.sample {
                let (meta_r, wave_r) = pin.split_top(2.0 * theme.space.row_h);
                let max_name = (meta_r.w / theme.char_width(theme.font.body)).max(8.0) as usize;
                dl.text(
                    meta_r.split_top(theme.space.row_h).0,
                    trim_path_tail(&sample.name, max_name),
                    theme.font.body,
                    true,
                    theme.accent.focus,
                    TextAlign::Left,
                );
                if let Some(meta_line) = browser.sample_meta_line.as_deref() {
                    dl.text(
                        meta_r.split_top(theme.space.row_h).1,
                        meta_line,
                        theme.font.small,
                        false,
                        theme.text.secondary,
                        TextAlign::Left,
                    );
                }
                let wave_box = wave_r.inset(0.0, 8.0);
                dl.fill(
                    Rect::new(wave_box.x, wave_box.y + wave_box.h * 0.5, wave_box.w, 1.0),
                    theme.border.subtle,
                );
                dl.peak_envelope(
                    wave_box,
                    &sample.peaks,
                    theme.accent.routing,
                    theme.glow.scope * 0.6,
                );
            } else {
                dl.text(
                    pin,
                    if browser.loading {
                        "Decoding sample preview…"
                    } else {
                        "Select a sample to preview its waveform"
                    },
                    theme.font.small,
                    false,
                    theme.text.muted,
                    TextAlign::Center,
                );
            }
        });

        let status_text = browser
            .error
            .as_ref()
            .map_or_else(|| browser.status.clone(), |e| format!("! {e}"));
        let status_area = draw_browser_actions(dl, bottom, &browser.actions, theme);
        let max_status = theme.fit_chars(status_area.w, theme.font.small);
        dl.text(
            status_area,
            trim_label(&status_text, max_status),
            theme.font.small,
            browser.error.is_some(),
            if browser.error.is_some() {
                theme.accent.alert
            } else {
                theme.text.secondary
            },
            TextAlign::Left,
        );
        draw_footer_hints(dl, hint_rect, &browser.hints, theme);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::BrowserEntryView;

    #[test]
    fn sample_browser_tail_truncates_deep_sample_paths_to_preserve_filename() {
        let theme = Theme::cadence_dark();
        let rect = Rect::new(20.0, 20.0, 640.0, 420.0);
        let browser = BrowserView {
            actions: vec![
                cadence_app::BrowserAction::Audition,
                cadence_app::BrowserAction::Load,
            ],
            title: "SAMPLE BROWSER".into(),
            destination: "Assign to Kick · Zone 1 · Sampler".into(),
            query: String::new(),
            searching: false,
            total: 1,
            filtered: 1,
            first: 0,
            selected: 0,
            scroll_offset: None,
            entries: vec![BrowserEntryView {
                index: 0,
                label: "factory-samples/vintage-machines/tr-909/kicks/bd_909_punch_01.wav".into(),
                category: "Drums".into(),
                path: "/studio/factory-samples/vintage-machines/tr-909/kicks/bd_909_punch_01.wav"
                    .into(),
                selected: true,
            }],
            loading: false,
            error: None,
            sample: None,
            sample_meta_line: None,
            status: "1 sample ready".into(),
            hints: Vec::new(),
        };
        let mut dl = DisplayList::new(680.0, 460.0, 1.0);
        dl.begin_overlay();
        draw_browser(&mut dl, rect, &browser, &theme);
        assert_eq!(dl.current_clip(), dl.viewport);
        let row = dl
            .overlay
            .texts
            .iter()
            .find(|t| t.text.contains("bd_909_punch_01.wav"))
            .expect("sample row must preserve trailing filename");
        assert!(
            row.text.starts_with("› …/"),
            "expected selected prefix + tail-truncated path `› …/`, got: {}",
            row.text
        );
    }
}
