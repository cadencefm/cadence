//! Sample Browser (`Cmd/Ctrl+Shift+B`, with GPU waveform preview) and Picker modal overlays.
use super::{
    draw_modal_sheet, draw_search_bar, draw_vertical_scrollbar, SearchBarSpec, SCROLLBAR_RESERVE_PX,
};
use crate::display::{
    centered_window_start, trim_label, trim_path_tail, DisplayList, Rect, TextAlign,
};
use crate::hit::{HitTarget, OverlayHit};
use crate::theme::Theme;
use cadence_app::{BrowserView, PickerView};

pub(super) fn draw_picker(dl: &mut DisplayList, rect: Rect, picker: &PickerView, theme: &Theme) {
    let inner = draw_modal_sheet(dl, rect, &picker.title, theme.accent.focus, theme);
    dl.with_clip(inner, |dl| {
        let (filter_row, rest) = inner.split_top(26.0);
        let (list_area, foot_row) = rest.split_bottom(22.0);
        draw_search_bar(
            dl,
            filter_row,
            &SearchBarSpec {
                query: picker.filter.as_deref().unwrap_or(""),
                searching: picker.searching,
                prefix: "/",
                placeholder: "/ filter…",
                filter_suffix: None,
                right_meta: None,
                active_accent: theme.accent.edit,
                filter_accent: theme.accent.focus,
                body_font: false,
                placeholder_when_empty_searching: false,
            },
            theme,
        );

        let row_h = 24.0;
        let visible = ((list_area.h - 8.0) / row_h).floor().max(1.0) as usize;
        let total = picker.items.len();
        let overflows = total > visible;
        let row_w = if overflows {
            (list_area.w - SCROLLBAR_RESERVE_PX).max(60.0)
        } else {
            list_area.w
        };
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
        let first = picker.scroll_offset.map_or_else(
            || centered_window_start(picker.cursor, total, visible),
            |off| off.min(total.saturating_sub(visible)),
        );
        let cw = theme.char_width(theme.font.small);
        for (idx, (name, detail, current)) in
            picker.items.iter().enumerate().skip(first).take(visible)
        {
            let y = list_area.y + 6.0 + (idx - first) as f32 * row_h;
            let r = Rect::new(list_area.x, y, row_w, row_h - 2.0);
            dl.push_hit_rect(r, HitTarget::Overlay(OverlayHit::Row(idx)));
            let sel = idx == picker.cursor;
            let (row_bg, row_border, row_fg) = theme.row_colors(sel, false);
            if sel {
                dl.panel(r, row_bg, row_border, theme.radii.badge, 1.0, 0.10);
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
        if overflows {
            draw_vertical_scrollbar(
                dl,
                Rect::new(
                    list_area.x,
                    list_area.y + 4.0,
                    list_area.w,
                    (list_area.h - 8.0).max(0.0),
                ),
                first as f32,
                visible as f32,
                total as f32,
                theme.accent.focus,
                theme,
            );
        }

        let foot_text = if picker.audition {
            "↑/↓ move · / filter (Enter apply · Esc clear) · A audition · Enter choose · Esc back"
        } else {
            "↑/↓ move · / filter (Enter apply · Esc clear) · Enter choose · Esc back"
        };
        let max_foot = (foot_row.w / cw).floor().max(12.0) as usize;
        dl.text(
            foot_row,
            trim_label(foot_text, max_foot),
            theme.font.small,
            false,
            theme.text.muted,
            TextAlign::Left,
        );
    });
}

pub(super) fn draw_browser(dl: &mut DisplayList, rect: Rect, browser: &BrowserView, theme: &Theme) {
    let inner = draw_modal_sheet(dl, rect, &browser.title, theme.accent.focus, theme);
    dl.with_clip(inner, |dl| {
        let (top, rest) = inner.split_top(50.0);
        let (body, bottom) = rest.split_bottom(46.0);

        let cw = theme.char_width(theme.font.small);
        let max_dest = (top.w / cw).floor().max(12.0) as usize;
        dl.text(
            Rect::new(top.x, top.y, top.w, 22.0),
            trim_label(browser.destination.as_str(), max_dest),
            theme.font.small,
            true,
            theme.accent.warning_key,
            TextAlign::Left,
        );
        let search_rect = Rect::new(top.x, top.y + 24.0, top.w, 24.0);
        let count_meta = format!("{} / {} files", browser.filtered, browser.total);
        draw_search_bar(
            dl,
            search_rect,
            &SearchBarSpec {
                query: &browser.query,
                searching: browser.searching,
                prefix: "/",
                placeholder: "/ filter…",
                filter_suffix: None,
                right_meta: Some(&count_meta),
                active_accent: theme.accent.edit,
                filter_accent: theme.accent.focus,
                body_font: false,
                placeholder_when_empty_searching: false,
            },
            theme,
        );

        let (list_rect, prev_rect) = body.split_left((body.w * 0.44).clamp(220.0, 380.0));
        let prev_rect = Rect::new(
            prev_rect.x + 12.0,
            prev_rect.y + 6.0,
            (prev_rect.w - 12.0).max(0.0),
            (prev_rect.h - 12.0).max(0.0),
        );

        // Sample list
        let list_inner = Rect::new(
            list_rect.x,
            list_rect.y + 6.0,
            list_rect.w,
            (list_rect.h - 12.0).max(0.0),
        );
        dl.panel(
            list_inner,
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.pill,
            1.0,
            0.0,
        );
        dl.with_clip(list_inner, |dl| {
            let row_h = 22.0;
            let visible = ((list_inner.h - 8.0) / row_h).floor().max(1.0) as usize;
            let total = browser.entries.len();
            let overflows = total > visible;
            let row_w = if overflows {
                (list_inner.w - 8.0 - SCROLLBAR_RESERVE_PX).max(40.0)
            } else {
                list_inner.w - 8.0
            };
            let selected = browser.entries.iter().position(|e| e.selected).unwrap_or(0);
            let first = browser.scroll_offset.map_or_else(
                || centered_window_start(selected, total, visible),
                |off| off.min(total.saturating_sub(visible)),
            );
            for (i, entry) in browser.entries.iter().enumerate().skip(first).take(visible) {
                let y = list_inner.y + 4.0 + (i - first) as f32 * row_h;
                let r = Rect::new(list_inner.x + 4.0, y, row_w, row_h - 1.0);
                dl.push_hit_rect(r, HitTarget::Overlay(OverlayHit::Row(entry.index)));
                let (row_bg, row_border, row_fg) = theme.row_colors(entry.selected, false);
                if entry.selected {
                    dl.panel(r, row_bg, row_border, theme.radii.badge, 1.0, 0.10);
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
            if overflows {
                draw_vertical_scrollbar(
                    dl,
                    list_inner.inset(2.0, 4.0),
                    first as f32,
                    visible as f32,
                    total as f32,
                    theme.accent.focus,
                    theme,
                );
            }
        });

        // GPU waveform preview pane on right.
        dl.panel(
            prev_rect,
            theme.surface.recessed,
            theme.border.hairline,
            theme.radii.pill,
            1.0,
            0.0,
        );
        let pin = prev_rect.inset(10.0, 8.0);
        dl.with_clip(pin, |dl| {
            if let Some(sample) = &browser.sample {
                let (meta_r, wave_r) = pin.split_top(44.0);
                let max_name = (meta_r.w / theme.char_width(theme.font.body)).max(8.0) as usize;
                dl.text(
                    Rect::new(meta_r.x, meta_r.y, meta_r.w, 20.0),
                    trim_path_tail(&sample.name, max_name),
                    theme.font.body,
                    true,
                    theme.accent.focus,
                    TextAlign::Left,
                );
                if let Some(meta_line) = browser.sample_meta_line.as_deref() {
                    dl.text(
                        Rect::new(meta_r.x, meta_r.y + 22.0, meta_r.w, 18.0),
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
        let max_status = (bottom.w / cw).floor().max(12.0) as usize;
        dl.text(
            Rect::new(bottom.x, bottom.y + 2.0, bottom.w, 20.0),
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
        let hint = if browser.searching {
            "type filter  ·  ↑/↓ select  ·  Enter apply filter  ·  Ctrl+u clear  ·  Esc clear search"
        } else if !browser.query.is_empty() {
            "↑/↓ select  ·  / search  ·  A audition  ·  Enter choose  ·  Esc clear filter"
        } else {
            "↑/↓ select  ·  / search  ·  A audition  ·  Enter choose  ·  r reload  ·  Esc back"
        };
        dl.text(
            Rect::new(bottom.x, bottom.y + 24.0, bottom.w, 20.0),
            trim_label(hint, max_status),
            theme.font.small,
            true,
            theme.accent.warning_key,
            TextAlign::Left,
        );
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
