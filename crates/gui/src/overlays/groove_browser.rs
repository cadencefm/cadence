//! Filter Groove Browser (`P` on Filter Effect deck / `Enter` on `env_pattern`) GPU modal overlay
//! composing the shared `draw_split_preview_browser` shell with a live step-velocity bar +
//! coupled-ODE envelope contour inspector.
use super::split_browser::{draw_split_preview_browser, SplitBrowserRowSpec, SplitBrowserSpec};
use crate::display::{trim_label, DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use cadence_app::{GrooveBrowserPreview, GrooveBrowserView};

pub(super) fn draw_groove_browser(
    dl: &mut DisplayList,
    rect: Rect,
    view: &GrooveBrowserView,
    theme: &Theme,
) {
    let title = format!(
        "FILTER GROOVES  ·  {}  [{}]",
        view.device_name, view.channel_name
    );
    let count_text = format!("{}/{} Grooves", view.items.len(), view.total_count);
    let empty_message = if view.query.is_empty() {
        "No filter grooves loaded · save custom grooves with S on a Filter deck".to_string()
    } else {
        format!("No filter grooves match '/{}'", view.query)
    };
    let rows: Vec<SplitBrowserRowSpec<'_>> = view
        .items
        .iter()
        .map(|item| SplitBrowserRowSpec {
            category: &item.category,
            category_accent: if item.smooth_attack {
                theme.accent.focus
            } else {
                theme.accent.routing
            },
            category_w: 92.0,
            name: &item.name,
            name_ratio: 0.44,
            name_min_w: 115.0,
            name_max_w: 210.0,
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
        original_status_text: "● ORIGINAL GROOVE  (↑/↓ previews live · zero undo until Enter)",
        count_text: &count_text,
        count_min_w: 96.0,
        count_max_w: 180.0,
        categories: &[],
        search_placeholder: "/ filter grooves by name, category, 1/32, smooth, or punch…",
        empty_message: &empty_message,
        cursor: view.cursor,
        scroll_offset: view.scroll_offset,
        rows: &rows,
        inspector_ratio: 0.42,
        inspector_min_w: 280.0,
        inspector_max_w: 390.0,
        preview_error: view.preview_error.as_deref(),
        footer_searching:
            "type filter  ·  ↑/↓ preview  ·  Enter apply filter  ·  Ctrl+u clear  ·  Esc cancel search",
        footer_filtered:
            "↑/↓ preview  ·  f fork  ·  s save  ·  o bank  ·  Space play  ·  / filter  ·  Enter load  ·  Esc clear",
        footer_normal:
            "↑/↓ preview  ·  f fork  ·  s save  ·  o bank  ·  Space play  ·  / filter  ·  Enter load (1 undo)  ·  Esc restore",
    };

    draw_split_preview_browser(dl, rect, &spec, theme, |dl, insp_inner| {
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
