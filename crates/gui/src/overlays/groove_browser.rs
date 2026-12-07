//! Filter Groove Browser (`P` on Filter Effect deck / `Enter` on `env_pattern`) GPU modal overlay
//! with live non-destructive preview indicator, `/` search bar, category badges, and live
//! step-velocity bar + coupled-ODE envelope contour preview.
use super::{
    draw_modal_sheet, draw_search_bar, draw_vertical_scrollbar, SearchBarSpec, SCROLLBAR_RESERVE_PX,
};
use crate::display::{centered_window_start, trim_label, DisplayList, Rect, TextAlign};
use crate::hit::{HitTarget, OverlayHit};
use crate::theme::Theme;
use cadence_app::{GrooveBrowserPreview, GrooveBrowserView};

pub(super) fn draw_groove_browser(
    dl: &mut DisplayList,
    rect: Rect,
    view: &GrooveBrowserView,
    theme: &Theme,
) {
    let accent = if view.searching {
        theme.accent.edit
    } else {
        theme.accent.focus
    };
    let title = format!(
        "FILTER GROOVES  ·  {}  [{}]",
        view.device_name, view.channel_name
    );
    let inner = draw_modal_sheet(dl, rect, &title, accent, theme);
    dl.with_clip(inner, |dl| {
        let (top, rest) = inner.split_top(58.0);
        let (body, footer) = rest.split_bottom(24.0);
        let cw = theme.char_width(theme.font.small);

        // Row 1: Live preview status pill + groove match count (unified with Preset Browser).
        let status_row = Rect::new(top.x, top.y, top.w, 24.0);
        let (pill_text, pill_color, pill_glow) = if let Some(name) = &view.live_preview_name {
            (
                format!("● LIVE PREVIEW: {name}  (non-destructive · Esc restores original)"),
                theme.accent.edit,
                theme.glow.edit_border * 0.40,
            )
        } else {
            (
                "● ORIGINAL GROOVE  (j/k previews live · zero undo until Enter)".into(),
                theme.accent.playhead,
                0.16,
            )
        };
        let count_text = format!("{}/{} Grooves", view.items.len(), view.total_count);
        let count_w = (count_text.chars().count() as f32 * cw + 16.0).clamp(96.0, 180.0);
        let (pill_rect, count_rect) = status_row.split_right(count_w);
        let pill_rect = Rect::new(
            pill_rect.x,
            pill_rect.y,
            (pill_rect.w - 8.0).max(0.0),
            pill_rect.h,
        );
        let (pbg, pborder, pfg) = theme.pill_colors(pill_color, true);
        dl.panel(pill_rect, pbg, pborder, theme.radii.badge, 1.1, pill_glow);
        let max_pill = ((pill_rect.w - 16.0) / cw).max(12.0) as usize;
        dl.text(
            pill_rect.inset(8.0, 0.0),
            trim_label(&pill_text, max_pill),
            theme.font.small,
            true,
            pfg,
            TextAlign::Left,
        );
        dl.panel(
            count_rect,
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.badge,
            1.0,
            0.0,
        );
        dl.text(
            count_rect,
            count_text,
            theme.font.small,
            true,
            theme.text.secondary,
            TextAlign::Center,
        );

        // Row 2: Shared `/` search bar.
        draw_search_bar(
            dl,
            Rect::new(top.x, top.y + 30.0, top.w, 26.0),
            &SearchBarSpec {
                query: &view.query,
                searching: view.searching,
                prefix: "/",
                placeholder: "/ filter grooves by name, category, 1/32, smooth, or punch…",
                filter_suffix: None,
                right_meta: None,
                active_accent: theme.accent.edit,
                filter_accent: theme.accent.focus,
                body_font: false,
                placeholder_when_empty_searching: false,
            },
            theme,
        );

        // Main split: left groove list (~58%) + right step-bar/envelope inspector (~42%).
        let body_area = body.inset(0.0, 6.0);
        let inspector_w = (body_area.w * 0.42).clamp(280.0, 390.0);
        let (list_pane, inspector_pane) = body_area.split_right(inspector_w);
        let list_pane = Rect::new(
            list_pane.x,
            list_pane.y,
            (list_pane.w - 10.0).max(0.0),
            list_pane.h,
        );

        dl.panel(
            list_pane,
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.pill,
            1.0,
            0.0,
        );
        let list_inner = list_pane.inset(6.0, 6.0);
        dl.with_clip(list_inner, |dl| {
            if view.items.is_empty() {
                let msg = if view.query.is_empty() {
                    "No filter grooves loaded · save custom grooves with S on a Filter deck".into()
                } else {
                    format!("No filter grooves match '/{}'", view.query)
                };
                dl.text(
                    Rect::new(
                        list_inner.x + 8.0,
                        list_inner.y + 12.0,
                        list_inner.w - 16.0,
                        22.0,
                    ),
                    msg,
                    theme.font.small,
                    false,
                    theme.text.muted,
                    TextAlign::Left,
                );
            } else {
                let row_h = 26.0;
                let visible = ((list_inner.h / row_h).floor() as usize).max(1);
                let total = view.items.len();
                let overflows = total > visible;
                let row_w = if overflows {
                    (list_inner.w - SCROLLBAR_RESERVE_PX).max(60.0)
                } else {
                    list_inner.w
                };
                let first = centered_window_start(view.cursor, total, visible);
                for (idx, item) in view.items.iter().enumerate().skip(first).take(visible) {
                    let y = list_inner.y + (idx - first) as f32 * row_h;
                    let row_rect = Rect::new(list_inner.x, y, row_w, row_h - 2.0);
                    dl.push_hit_rect(row_rect, HitTarget::Overlay(OverlayHit::Row(idx)));
                    let (row_bg, row_border, row_fg) = theme.row_colors(item.selected, false);
                    if item.selected {
                        dl.panel(row_rect, row_bg, row_border, theme.radii.badge, 1.2, 0.14);
                    }
                    let cat_w = 92.0;
                    let cat_rect =
                        Rect::new(row_rect.x + 4.0, row_rect.y + 3.0, cat_w, row_rect.h - 6.0);
                    let cat_accent = if item.smooth_attack {
                        theme.accent.focus
                    } else {
                        theme.accent.routing
                    };
                    let (cat_bg, cat_border, cat_fg) = theme.pill_colors(cat_accent, false);
                    dl.panel(cat_rect, cat_bg, cat_border, theme.radii.badge, 0.8, 0.0);
                    let max_cat = ((cat_w - 6.0) / cw).max(4.0) as usize;
                    dl.text(
                        cat_rect,
                        trim_label(&item.category, max_cat),
                        theme.font.small - 0.5,
                        true,
                        cat_fg,
                        TextAlign::Center,
                    );

                    let name_x = cat_rect.right() + 8.0;
                    let name_w = (row_rect.w * 0.44).clamp(115.0, 210.0);
                    let max_name = ((name_w - 4.0) / cw).max(6.0) as usize;
                    let name_label = if item.is_original {
                        format!("{} ●", item.name)
                    } else {
                        item.name.clone()
                    };
                    dl.text(
                        Rect::new(name_x, row_rect.y, name_w, row_rect.h),
                        trim_label(&name_label, max_name),
                        theme.font.small,
                        item.selected,
                        if item.selected {
                            row_fg
                        } else {
                            theme.text.primary
                        },
                        TextAlign::Left,
                    );

                    let sum_x = name_x + name_w + 6.0;
                    let sum_w = (row_rect.right() - sum_x - 6.0).max(0.0);
                    if sum_w > 40.0 {
                        let max_sum = (sum_w / cw).max(4.0) as usize;
                        dl.text(
                            Rect::new(sum_x, row_rect.y, sum_w, row_rect.h),
                            trim_label(&item.summary, max_sum),
                            theme.font.small - 0.5,
                            false,
                            if item.selected {
                                theme.text.secondary
                            } else {
                                theme.text.muted
                            },
                            TextAlign::Right,
                        );
                    }
                }
                if overflows {
                    draw_vertical_scrollbar(
                        dl,
                        list_inner,
                        first as f32,
                        visible as f32,
                        total as f32,
                        theme.accent.focus,
                        theme,
                    );
                }
            }
        });

        // Right inspector panel: step-velocity bars + ODE envelope contour + metadata.
        dl.panel(
            inspector_pane,
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.pill,
            1.0,
            0.0,
        );
        let insp_inner = inspector_pane.inset(10.0, 8.0);
        dl.with_clip(insp_inner, |dl| {
            if let Some(prev) = &view.selected_preview {
                draw_groove_inspector(dl, insp_inner, prev, &view.bank_source, theme);
            } else {
                dl.text(
                    Rect::new(insp_inner.x, insp_inner.y, insp_inner.w, 20.0),
                    "No groove selected",
                    theme.font.small,
                    false,
                    theme.text.muted,
                    TextAlign::Left,
                );
            }
            if let Some(err) = &view.preview_error {
                dl.text(
                    Rect::new(insp_inner.x, insp_inner.bottom() - 30.0, insp_inner.w, 28.0),
                    format!("! {err}"),
                    theme.font.small,
                    true,
                    theme.accent.alert,
                    TextAlign::Left,
                );
            }
        });

        // Footer legend.
        let footer_text = if view.searching {
            "type filter  ·  ↑/↓ preview  ·  Enter apply filter  ·  Ctrl+u clear  ·  Esc cancel search"
        } else if !view.query.is_empty() {
            "j/k preview  ·  f fork  ·  s save  ·  o bank  ·  Space play  ·  / filter  ·  Enter load  ·  Esc clear"
        } else {
            "j/k preview  ·  f fork  ·  s save  ·  o bank  ·  Space play  ·  / filter  ·  Enter load (1 undo)  ·  Esc restore"
        };
        let max_foot = (footer.w / cw).floor().max(12.0) as usize;
        dl.text(
            footer,
            trim_label(footer_text, max_foot),
            theme.font.small,
            true,
            theme.accent.warning_key,
            TextAlign::Left,
        );
    });
}

fn draw_groove_inspector(
    dl: &mut DisplayList,
    area: Rect,
    prev: &GrooveBrowserPreview,
    bank_source: &str,
    theme: &Theme,
) {
    let cw = theme.char_width(theme.font.small);
    let max_title = ((area.w - 4.0) / theme.char_width(theme.font.body)).max(8.0) as usize;
    dl.text(
        Rect::new(area.x, area.y, area.w, 20.0),
        trim_label(&prev.name, max_title),
        theme.font.body,
        true,
        theme.accent.focus,
        TextAlign::Left,
    );
    let contour = if prev.smooth_attack {
        "Smooth"
    } else {
        "Punch"
    };
    let sub = format!(
        "Slot {:02} · {} · 1/{} · {}st · {contour}",
        prev.id, prev.category, prev.resolution, prev.length
    );
    let max_sub = ((area.w - 4.0) / cw).max(10.0) as usize;
    dl.text(
        Rect::new(area.x, area.y + 22.0, area.w, 16.0),
        trim_label(&sub, max_sub),
        theme.font.small,
        false,
        theme.accent.routing,
        TextAlign::Left,
    );
    dl.fill(
        Rect::new(area.x, area.y + 42.0, area.w, 1.0),
        theme.border.hairline,
    );

    // Step-velocity bar & coupled-ODE envelope contour card.
    let card_h = (area.h - 170.0).clamp(96.0, 168.0);
    let card_rect = Rect::new(area.x, area.y + 50.0, area.w, card_h);
    dl.panel(
        card_rect,
        theme.dimmed(theme.surface.canvas, 0.85),
        theme.border.subtle,
        theme.radii.badge,
        1.0,
        0.0,
    );
    let plot = card_rect.inset(8.0, 8.0);
    let env_col = if prev.env_amount < 0.0 {
        theme.accent.alert
    } else {
        theme.accent.modulation
    };
    crate::decks::effect::filter::draw_filter_env_plot(
        dl,
        plot,
        &crate::decks::effect::filter::FilterEnvPlotSpec {
            steps: &prev.steps,
            env_curve: &prev.env_curve,
            resolution: prev.resolution,
            smooth_attack: prev.smooth_attack,
            active_step: None,
            env_col,
            bypassed: false,
        },
        theme,
    );

    // Metadata lines below the contour plot.
    let details = [
        format!(
            "Cycle: {}  ·  Hits: {}/{}  ·  Peak: {}/127",
            prev.cycle_label, prev.active_hits, prev.length, prev.peak_velocity
        ),
        format!(
            "Attack: {}",
            if prev.smooth_attack {
                "Smooth wah slew (18 ms)"
            } else {
                "Snappy percussive trigger (1.5 ms)"
            }
        ),
        format!(
            "Filter Env: {:+.1} oct  ·  Decay: {:.0} ms",
            prev.env_amount, prev.env_decay_ms
        ),
        format!("Bank: {bank_source}"),
    ];
    let mut y = card_rect.bottom() + 10.0;
    for line in &details {
        if y + 18.0 > area.bottom() - 28.0 {
            break;
        }
        dl.text(
            Rect::new(area.x, y, area.w, 18.0),
            trim_label(line, max_sub),
            theme.font.small,
            false,
            theme.text.secondary,
            TextAlign::Left,
        );
        y += 21.0;
    }
}
