//! GPU Bank deck: dual-live row-oriented Launchpad (Lanes as horizontal rows,
//! Launch slots as horizontal cards left-to-right), section launcher strip,
//! and searchable material library.
use crate::chrome::{draw_deck_frame, DeckFrameSpec};
use crate::display::{centered_window_start, trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{BankHit, HitTarget};
use crate::overlays::{draw_vertical_scrollbar, SCROLLBAR_RESERVE_PX};
use crate::theme::Theme;
use crate::widgets::primitives::{draw_dashed_rect_outline, draw_glass_top_sheen};
use cadence_app::view::{
    BankCapacity, BankDeckView, BankLaneGroup, BankLaunchEntry, BankLaunchStatus, BankSectionItem,
    ListZoom, PhaseMode, UiModeKind,
};

const PART_ARROW_W: f32 = 12.0;
const SECTION_HEADER: f32 = 18.0;
const PILL_H: f32 = 20.0;
const PILL_GAP: f32 = 4.0;
const PARTS_GAP: f32 = 6.0;
const MATERIAL_PAD: f32 = 5.0;
const MATERIAL_HEADER: f32 = 18.0;

fn material_row_h(zoom: ListZoom) -> f32 {
    34.0 * zoom.vertical()
}

fn section_limit(h: f32, zoomed: bool) -> usize {
    if h < 160.0 {
        0
    } else if zoomed {
        3
    } else {
        2
    }
}

fn launch_height(
    h: f32,
    section_h: f32,
    zoomed: bool,
    lanes: usize,
    has_material: bool,
) -> Option<f32> {
    if (lanes == 0 && !zoomed) || h - section_h < 92.0 {
        return None;
    }
    let end = if zoomed && !has_material {
        h
    } else if zoomed {
        h * 0.62
    } else {
        h * 0.52
    };
    Some((end - section_h).max(0.0))
}

fn slot_capacity(strip_w: f32, min_card_w: f32, gap: f32, total: usize) -> usize {
    let fit = |w: f32| ((w + gap) / (min_card_w + gap)).floor().max(1.0) as usize;
    let raw = fit(strip_w);
    if total > raw {
        fit(strip_w - PART_ARROW_W * 2.0)
    } else {
        raw
    }
}

struct LaunchGeometry {
    header_h: f32,
    row_h: f32,
    card_h: f32,
    rows: usize,
    consumed_h: f32,
    lane_hdr_w: f32,
    cards_offset: f32,
    strip_w: f32,
    card_gap: f32,
    min_card_w: f32,
    max_card_w: f32,
}

impl LaunchGeometry {
    fn new(w: f32, h: f32, zoomed: bool, lanes: usize, zoom: ListZoom) -> Self {
        let header_h = if zoomed { 22.0 } else { 18.0 };
        let body_h = (h - header_h).max(0.0);
        let base_row = if zoomed {
            56.0
        } else if w >= 380.0 && body_h >= 140.0 {
            36.0
        } else {
            26.0
        };
        let gap = if zoomed { 6.0 } else { 4.0 };
        let row_h = (base_row * zoom.vertical()).max(20.0 + gap);
        let card_h = row_h - gap;
        let rows = (body_h / row_h).floor().max(1.0) as usize;
        let body_used = if lanes == 0 {
            32.0
        } else if card_h > body_h + 1.0 {
            0.0
        } else {
            lanes.min(rows) as f32 * row_h
        };
        let consumed_h = if h < 36.0 || w < 80.0 {
            0.0
        } else {
            (header_h + body_used).min(h)
        };
        let lane_hdr_w = if zoomed {
            (w * 0.19).clamp(156.0, 220.0)
        } else {
            (w * 0.30).clamp(84.0, 134.0)
        };
        let cards_offset = lane_hdr_w + if zoomed { 8.0 } else { 6.0 };
        let scrollbar = if lanes > rows {
            SCROLLBAR_RESERVE_PX
        } else {
            0.0
        };
        Self {
            header_h,
            row_h,
            card_h,
            rows,
            consumed_h,
            lane_hdr_w,
            cards_offset,
            strip_w: (w - cards_offset - scrollbar).max(0.0),
            card_gap: gap,
            min_card_w: (if zoomed { 104.0 } else { 66.0 }) * zoom.horizontal(),
            max_card_w: (if zoomed { 196.0 } else { 152.0 }) * zoom.horizontal(),
        }
    }
}

pub(crate) fn update_bank_viewport(
    app: &mut cadence_app::App,
    tile: cadence_app::layout::TileId,
    w: f32,
    h: f32,
) {
    let Some(context) = app.bank_viewport_context(tile) else {
        return;
    };
    let zoomed = app.layout().zoomed();
    let family = app.config().font_family;
    let metrics = crate::font::global_slug_atlas().metrics_for(family, false);
    let font = crate::metrics::FontTokens::from_family(family, metrics, 1.0);
    let limit = section_limit(h, zoomed);
    let sections = if limit > 0 {
        app.bank_sections_view()
    } else {
        Vec::new()
    };
    let window = paginate_section_pills(
        &sections,
        app.is_jam(),
        context.section_scroll,
        w,
        font.small * font.mono_advance_ratio,
        limit,
    );
    let section_h = window.height();
    let parts = launch_height(h, section_h, zoomed, context.lanes, context.has_material);
    let geometry = LaunchGeometry::new(
        w,
        parts.unwrap_or_default(),
        zoomed,
        context.lanes,
        context.zoom,
    );
    let slots = slot_capacity(
        geometry.strip_w,
        geometry.min_card_w,
        geometry.card_gap,
        context.slots,
    );
    let material_h = h
        - section_h
        - parts.map_or(0.0, |_| geometry.consumed_h + PARTS_GAP)
        - MATERIAL_PAD
        - MATERIAL_HEADER;
    let material = (material_h / material_row_h(context.zoom)).floor().max(1.0) as usize;
    app.set_bank_viewport(
        tile,
        BankCapacity::new(
            geometry.rows,
            material,
            slots,
            window.total_rows,
            limit,
            window.first_row,
        ),
    );
}

fn draw_bank_empty_create_row(
    dl: &mut DisplayList,
    row: Rect,
    hint: &str,
    material: bool,
    theme: &Theme,
) {
    if row.is_empty() {
        return;
    }
    let label = if material { "+ New Material" } else { "+ Lane" };
    let pill_w = (label.chars().count() as f32 * theme.char_width(theme.font.small)
        + theme.space.lg)
        .min(row.w);
    let pill_h = 20.0_f32.min(row.h);
    let pill_y = row.y + (row.h - pill_h) * 0.5;
    let pill = Rect::new(row.x, pill_y, pill_w, pill_h);
    let (pbg, pbdr, pfg) = theme.pill_colors(theme.accent.focus, true);
    dl.panel(
        pill,
        pbg,
        pbdr,
        theme.radii.pill,
        theme.stroke.hairline,
        theme.glow.active,
    );
    dl.text(pill, label, theme.font.small, true, pfg, TextAlign::Center);
    dl.push_hit_rect(pill, HitTarget::Bank(BankHit::EmptyCreate { material }));

    let tx = pill.right() + 8.0;
    if tx < row.right() {
        let max_c = ((row.right() - tx) / theme.char_width(theme.font.small)) as usize;
        dl.text(
            Rect::new(tx, row.y, row.right() - tx, row.h),
            trim_label(hint, max_c),
            theme.font.small,
            false,
            theme.text.muted,
            TextAlign::Left,
        );
    }
}

pub fn draw_bank(
    dl: &mut DisplayList,
    area: Rect,
    view: &BankDeckView,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    let title = match &view.search_query {
        Some(q) => format!("BANK  /{q}"),
        None => "BANK".into(),
    };
    let badge = if let Some(n) = view.staging_count {
        format!("◇ STAGED ({n})")
    } else if area.w >= 480.0 {
        format!("{} lanes · {} defs", view.lanes.len(), view.total_patterns)
    } else {
        format!("{} defs", view.total_patterns)
    };
    let inner = draw_deck_frame(
        dl,
        area,
        &DeckFrameSpec {
            title: &title,
            right_badge: Some(&badge),
            accent: theme.accent.focus,
            focused,
            mode,
        },
        theme,
    );
    if inner.w < 80.0 || inner.h < 60.0 {
        return;
    }
    dl.with_lens_geometry(inner, theme, |dl, inner, theme| {
        let mut y = inner.y;

        // 1. Sections quick-jump strip, row-paginated so the active/queued/staged section
        // stays visible while supporting independent pointer wheel scrolling.
        let max_rows = section_limit(inner.h, view.zoomed);
        if !view.sections.is_empty() && max_rows > 0 {
            let cw = theme.char_width(theme.font.small);
            let section_scroll = (!view.section_follow_active).then_some(view.section_scroll);
            let section_window = paginate_section_pills(
                &view.sections,
                view.jam_active,
                section_scroll,
                inner.w,
                cw,
                max_rows,
            );
            let pill_h = PILL_H;
            let row_gap = PILL_GAP;
            let sec_rows_h = section_window.height() - SECTION_HEADER;
            dl.push_hit_rect(
                Rect::new(inner.x, y, inner.w, SECTION_HEADER + sec_rows_h),
                HitTarget::Bank(BankHit::SectionsPane),
            );

            let bank_count = view.section_bank_count.max(
                view.sections
                    .len()
                    .div_ceil(cadence_app::SECTION_KEYS.len())
                    .max(1),
            );
            let bank_badge = (bank_count > 1).then(|| {
                let bank_num = (view.section_bank + 1).min(bank_count);
                format!("B{bank_num}/{bank_count}")
            });
            let range_font = theme.font.caption;
            let range_w = section_window.range_label.as_ref().map_or(0.0, |txt| {
                (txt.chars().count() as f32 * theme.char_width(range_font) + 8.0)
                    .min(inner.w * 0.55)
            });
            let badge_font = theme.font.micro;
            let badge_w = bank_badge.as_ref().map_or(0.0, |txt| {
                txt.chars().count() as f32 * theme.char_width(badge_font) + 10.0
            });
            let badge_gaps = match (bank_badge.is_some(), range_w > 0.0) {
                (true, true) => 8.0,
                (true, false) => 4.0,
                (false, _) => 0.0,
            };
            let sec_hdr = if view.jam_active {
                "SECTIONS · JAM"
            } else {
                "SECTIONS"
            };
            let hdr_w = (inner.w - range_w - badge_w - badge_gaps).max(0.0);
            let max_sec_hdr = (hdr_w / cw) as usize;
            dl.text(
                Rect::new(inner.x, y, hdr_w, 16.0),
                trim_label(sec_hdr, max_sec_hdr),
                theme.font.small,
                true,
                if view.jam_active {
                    theme.accent.warning_key
                } else {
                    theme.text.muted
                },
                TextAlign::Left,
            );
            if let Some(badge_txt) = &bank_badge {
                let bx = inner.right() - range_w - badge_w - if range_w > 0.0 { 4.0 } else { 0.0 };
                let br = Rect::new(bx.max(inner.x), y + 1.0, badge_w, 14.0);
                let b_accent = if view.jam_active {
                    theme.accent.warning_key
                } else {
                    theme.accent.focus
                };
                let (bg, border, fg) = theme.pill_colors(b_accent, true);
                dl.panel(
                    br,
                    bg,
                    border,
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.none,
                );
                dl.text(
                    br,
                    badge_txt.as_str(),
                    badge_font,
                    true,
                    fg,
                    TextAlign::Center,
                );
            }
            if let Some(range_txt) = &section_window.range_label {
                dl.text(
                    Rect::new(inner.right() - range_w, y, range_w, 16.0),
                    range_txt.as_str(),
                    range_font,
                    view.jam_active || focused,
                    if view.jam_active {
                        theme.accent.warning_key
                    } else if focused {
                        theme.accent.focus
                    } else {
                        theme.text.secondary
                    },
                    TextAlign::Right,
                );
            }
            y += SECTION_HEADER;

            for (row_idx, row) in section_window.rows.iter().enumerate() {
                let ry = y + row_idx as f32 * (pill_h + row_gap);
                for pill in row {
                    let sec = &view.sections[pill.index];
                    let r = Rect::new(inner.x + pill.x_offset, ry, pill.width, pill_h);
                    let (fill_top, fill_bot, border, fg, glow, emph) = if sec.staged {
                        let (bg, border, fg) = theme.pill_colors(theme.accent.modulation, true);
                        (
                            bg,
                            theme.tint_surface(theme.accent.modulation, 0.30),
                            border,
                            fg,
                            0.28,
                            true,
                        )
                    } else if sec.queued {
                        let (bg, border, fg) = theme.pill_colors(theme.accent.warning_key, true);
                        (
                            bg,
                            theme.tint_surface(theme.accent.warning_key, 0.30),
                            border,
                            fg,
                            0.35,
                            true,
                        )
                    } else if sec.active {
                        let (bg, border, fg) = theme.pill_colors(theme.accent.playhead, true);
                        (
                            bg,
                            theme.tint_surface(theme.accent.playhead, 0.28),
                            border,
                            fg,
                            0.25,
                            true,
                        )
                    } else {
                        (
                            theme.surface.elevated,
                            theme.surface.recessed,
                            theme.border.subtle,
                            theme.text.secondary,
                            0.0,
                            false,
                        )
                    };
                    if sec.staged {
                        dl.quad_full(
                            r,
                            QuadStyle::gradient(fill_top, fill_bot)
                                .with_radius(theme.radii.badge)
                                .with_emissive(glow),
                        );
                        draw_dashed_rect_outline(dl, r, 1.2, border, 4.0, 2.5);
                    } else {
                        dl.quad_full(
                            r,
                            QuadStyle::gradient(fill_top, fill_bot)
                                .with_radius(theme.radii.badge)
                                .with_border(border, theme.stroke.hairline)
                                .with_emissive(glow),
                        );
                    }
                    if emph {
                        draw_glass_top_sheen(dl, r, 4.0, theme.glass.highlight);
                    }
                    let max_pill_c = ((r.w - 10.0).max(0.0) / cw).floor().max(1.0) as usize;
                    dl.text(
                        r.inset(5.0, 0.0),
                        trim_label(&pill.label, max_pill_c),
                        theme.font.small,
                        sec.active || sec.queued || sec.staged,
                        fg,
                        TextAlign::Left,
                    );
                    dl.push_hit_rect(r, HitTarget::Bank(BankHit::SectionPill(pill.index)));
                }
            }
            y += sec_rows_h;
        }

        // 2. Simultaneously live row-oriented Lane × Part Launchpad strip above Material library.
        if let Some(parts_h) = launch_height(
            inner.h,
            y - inner.y,
            view.zoomed,
            view.lanes.len(),
            view.total_patterns > 0,
        ) {
            let parts_area = Rect::new(inner.x, y, inner.w, parts_h);
            let used_h = draw_bank_parts_rows(dl, parts_area, view, focused, view.zoomed, theme);
            if view.zoomed && view.patterns.is_empty() && view.total_patterns == 0 {
                return;
            }
            y += used_h + PARTS_GAP;
        }

        // 3. Simultaneously live Material pattern library below.
        let mat_pane_rect = Rect::new(inner.x, y, inner.w, (inner.bottom() - y).max(0.0));
        dl.push_hit_rect(mat_pane_rect, HitTarget::Bank(BankHit::MaterialPane));
        dl.fill(Rect::new(inner.x, y, inner.w, 1.0), theme.border.subtle);
        y += MATERIAL_PAD;
        let mat_hdr = "MATERIAL";
        let max_mat_hdr = (inner.w / theme.char_width(theme.font.small)) as usize;
        dl.text(
            Rect::new(inner.x, y, inner.w, 16.0),
            trim_label(mat_hdr, max_mat_hdr),
            theme.font.small,
            focused,
            if focused {
                theme.text.secondary
            } else {
                theme.text.muted
            },
            TextAlign::Left,
        );
        y += MATERIAL_HEADER;

        if view.patterns.is_empty() {
            if view.total_patterns == 0 {
                draw_bank_empty_create_row(
                    dl,
                    Rect::new(inner.x, y + 6.0, inner.w, 24.0),
                    "No material yet",
                    true,
                    theme,
                );
            } else {
                dl.text(
                    Rect::new(inner.x, y + 6.0, inner.w, 24.0),
                    "No matching material",
                    theme.font.small,
                    false,
                    theme.text.muted,
                    TextAlign::Left,
                );
            }
            return;
        }

        let item_h = material_row_h(view.zoom);
        let list_top = y;
        let list_h = (inner.bottom() - list_top).max(0.0);
        let visible = (list_h / item_h).floor().max(1.0) as usize;
        let total_pats = view.patterns.len();
        let overflows = total_pats > visible;
        let row_w = if overflows {
            (inner.w - SCROLLBAR_RESERVE_PX).max(40.0)
        } else {
            inner.w
        };
        let sel_idx = view.patterns.iter().position(|p| p.selected);
        let first = if view.material_follow_selection {
            cadence_app::view::mixer_detail_scroll_window(
                sel_idx,
                total_pats,
                visible,
                view.material_scroll,
            )
        } else {
            view.material_scroll.min(total_pats.saturating_sub(visible))
        };
        let pill_font = theme.font.micro;
        let pill_cw = theme.char_width(pill_font);
        for (vis_idx, pat) in view.patterns.iter().skip(first).take(visible).enumerate() {
            if y + item_h > inner.bottom() + 2.0 {
                break;
            }
            let r = Rect::new(inner.x, y, row_w, item_h - 3.0);
            dl.push_hit_rect(r, HitTarget::Bank(BankHit::MaterialRow(first + vis_idx)));
            let is_bypassed = pat.bypassed;
            let col = if is_bypassed {
                theme.badges.bypass
            } else {
                theme.track_color(pat.id as usize)
            };
            let (row_bg, row_border, _) = theme.row_colors(pat.selected, pat.selected && focused);
            if pat.selected && focused {
                dl.panel(
                    r,
                    row_bg,
                    theme.subtle_border(col),
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.subtle,
                );
                draw_glass_top_sheen(dl, r, 4.0, theme.glass.highlight);
            } else if pat.selected {
                dl.panel(
                    r,
                    row_bg,
                    row_border,
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.none,
                );
            } else {
                dl.rounded(
                    r,
                    theme.dimmed(theme.surface.recessed, theme.opacity.secondary),
                    theme.radii.badge,
                );
            }
            dl.fill(Rect::new(r.x + 1.0, r.y + 3.0, 3.0, r.h - 6.0), col);

            // Right-aligned compact status/pointer pills (`×N`, `UNUSED`, `BYP`).
            let mut right_pills: Vec<(&str, crate::theme::Color)> = Vec::with_capacity(2);
            if pat.unused {
                right_pills.push(("UNUSED", theme.badges.warning));
            } else if let Some(pb) = pat.pointer_badge.as_deref() {
                right_pills.push((pb, theme.badges.pointer));
            }
            if is_bypassed {
                right_pills.push(("BYP", theme.badges.bypass));
            }
            let mut pill_right = r.right() - 5.0;
            if pat.normalized_values {
                pill_right -= crate::widgets::primitives::modulation_jack(dl, r, theme);
            }
            let pill_h = 14.0;
            let pill_y = r.y + 2.0;
            for (lbl, pcol) in right_pills.iter().rev() {
                let pw = (lbl.chars().count() as f32 * pill_cw + 8.0).clamp(22.0, 56.0);
                if pill_right - pw < r.x + 68.0 {
                    break;
                }
                let pr = Rect::new(pill_right - pw, pill_y, pw, pill_h);
                let (pbg, pborder, pfg) = theme.pill_colors(*pcol, false);
                dl.panel(
                    pr,
                    pbg,
                    pborder,
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.none,
                );
                dl.text(pr, *lbl, pill_font, true, pfg, TextAlign::Center);
                pill_right -= pw + 4.0;
            }

            let name_w = (pill_right - (r.x + 10.0) - 2.0).max(20.0);
            let max_c = (name_w / theme.char_width(theme.font.small)) as usize;
            let display_name = if pat.named {
                pat.name.clone()
            } else {
                format!("· {}", pat.name)
            };
            dl.text(
                Rect::new(r.x + 10.0, r.y + 1.0, name_w, 16.0),
                trim_label(&display_name, max_c),
                theme.font.small,
                pat.selected,
                if pat.selected {
                    theme.text.primary
                } else if !pat.named {
                    theme.text.secondary
                } else {
                    theme.text.primary
                },
                TextAlign::Left,
            );
            let kind_clean = pat.kind_summary.as_str();
            let sub_text = if pat.unused {
                format!("{kind_clean} · {} steps · unused", pat.period)
            } else if !pat.named && pat.pointer_count >= 2 {
                format!("{kind_clean} · {} steps · shared", pat.period)
            } else {
                format!("{kind_clean} · {} steps", pat.period)
            };
            let sub_max = ((r.w - 14.0) / theme.char_width(theme.font.caption)) as usize;
            dl.text(
                Rect::new(r.x + 10.0, r.y + 16.0, r.w - 14.0, 14.0),
                trim_label(&sub_text, sub_max),
                theme.font.caption,
                false,
                if pat.unused {
                    theme.accent.warning_key
                } else if pat.selected {
                    theme.text.secondary
                } else {
                    theme.text.muted
                },
                TextAlign::Left,
            );
            y += item_h;
        }
        if overflows {
            draw_vertical_scrollbar(
                dl,
                Rect::new(inner.x, list_top, inner.w, list_h),
                first as f32,
                visible as f32,
                total_pats as f32,
                if focused {
                    theme.accent.focus
                } else {
                    theme.text.secondary
                },
                theme,
            );
        }
    });
}

/// Shared row-oriented Launchpad renderer for both compact and zoomed (`zz`) Bank.
/// Lanes are horizontal rows; each Lane's Parts are horizontal cards left-to-right.
/// Returns the vertical height consumed inside `area`.
fn draw_bank_parts_rows(
    dl: &mut DisplayList,
    area: Rect,
    view: &BankDeckView,
    focused: bool,
    zoomed: bool,
    theme: &Theme,
) -> f32 {
    if area.h < 36.0 || area.w < 80.0 {
        return 0.0;
    }
    let geometry = LaunchGeometry::new(area.w, area.h, zoomed, view.lanes.len(), view.zoom);
    dl.push_hit_rect(
        Rect::new(area.x, area.y, area.w, geometry.consumed_h),
        HitTarget::Bank(BankHit::LaunchPane),
    );
    let mut y = area.y;
    let lane_hdr_w = geometry.lane_hdr_w;
    let cards_x = area.x + geometry.cards_offset;
    let cards_w = geometry.strip_w;
    let card_gap = geometry.card_gap;
    let min_card_w = geometry.min_card_w;
    let max_card_w = geometry.max_card_w;
    let part_scroll = (!view.part_follow_selection).then_some(view.part_scroll);

    // Header strip with axis-aligned horizontal scroll indicator (`◀`/`▶`) reflecting the actual visible slice.
    let sel_lane_scroll = view.lanes.get(view.selected_lane_idx).and_then(|l| {
        if l.launches.is_empty() {
            return None;
        }
        let (vis, has_left, has_right) = visible_part_slice(
            l,
            true,
            view.selected_launch_idx,
            part_scroll,
            cards_w,
            min_card_w,
            card_gap,
        );
        if has_left || has_right {
            let first = vis.first().map_or(1, |p| p.slot_num);
            let last = vis.last().map_or(first, |p| p.slot_num);
            let lt = if has_left { "◀ " } else { "" };
            let rt = if has_right { " ▶" } else { "" };
            Some(format!("{lt}{first}–{last}/{}{rt}", l.total_launches))
        } else {
            None
        }
    });
    let scroll_w = if sel_lane_scroll.is_some() { 96.0 } else { 0.0 };
    let hdr_txt = if view.jam_active {
        "LIVE LAUNCH"
    } else if zoomed {
        "LAUNCHPAD"
    } else {
        "LAUNCH"
    };
    let max_hdr = ((area.w - scroll_w).max(0.0) / theme.char_width(theme.font.small)) as usize;
    dl.text(
        Rect::new(area.x, y, (area.w - scroll_w).max(0.0), 16.0),
        trim_label(hdr_txt, max_hdr),
        theme.font.small,
        focused || zoomed,
        if view.jam_active {
            theme.accent.warning_key
        } else if focused || zoomed {
            theme.text.secondary
        } else {
            theme.text.muted
        },
        TextAlign::Left,
    );
    if let Some(scroll_txt) = sel_lane_scroll {
        dl.text(
            Rect::new(area.right() - scroll_w, y, scroll_w, 16.0),
            scroll_txt,
            theme.font.caption,
            focused || zoomed,
            if focused || zoomed {
                theme.accent.focus
            } else {
                theme.text.secondary
            },
            TextAlign::Right,
        );
    }
    y += geometry.header_h;

    if view.lanes.is_empty() {
        draw_bank_empty_create_row(
            dl,
            Rect::new(area.x, y + 6.0, area.w, 24.0),
            "No lanes yet",
            false,
            theme,
        );
        return (y + 32.0 - area.y).min(area.h);
    }

    let body_top = y;
    let body_h = (area.bottom() - body_top).max(0.0);
    let row_h = geometry.row_h;
    let card_h = geometry.card_h;
    let avail_lanes = geometry.rows;
    let total_lanes = view.lanes.len();
    let lanes_overflow = total_lanes > avail_lanes;
    let strip_cards_w = cards_w;
    let first_lane = if view.lane_follow_selection {
        cadence_app::view::mixer_detail_scroll_window(
            Some(view.selected_lane_idx),
            total_lanes,
            avail_lanes,
            view.lane_scroll,
        )
    } else {
        view.lane_scroll
            .min(total_lanes.saturating_sub(avail_lanes))
    };

    for (li, lane) in view
        .lanes
        .iter()
        .enumerate()
        .skip(first_lane)
        .take(avail_lanes)
    {
        if y + card_h > area.bottom() + 1.0 {
            break;
        }
        let lane_col = theme.track_color(li);
        let lane_sel = li == view.selected_lane_idx;
        let hdr = Rect::new(area.x, y, lane_hdr_w, card_h);
        draw_lane_row_header(
            dl,
            hdr,
            li,
            lane,
            lane_col,
            lane_sel,
            view.jam_active,
            zoomed,
            theme,
        );

        let strip = Rect::new(cards_x, y, strip_cards_w, card_h);
        if strip.w >= 32.0 {
            draw_lane_part_cards(
                dl,
                strip,
                li,
                lane,
                lane_sel,
                focused,
                view.selected_launch_idx,
                part_scroll,
                min_card_w,
                max_card_w,
                card_gap,
                zoomed,
                theme,
            );
        }
        y += row_h;
    }
    if lanes_overflow {
        draw_vertical_scrollbar(
            dl,
            Rect::new(area.x, body_top, area.w, body_h),
            first_lane as f32,
            avail_lanes as f32,
            total_lanes as f32,
            if focused || zoomed {
                theme.accent.focus
            } else {
                theme.text.secondary
            },
            theme,
        );
    }
    (y - area.y).min(area.h)
}

#[allow(clippy::too_many_arguments)]
fn draw_lane_row_header(
    dl: &mut DisplayList,
    hdr: Rect,
    lane_index: usize,
    lane: &BankLaneGroup,
    lane_col: crate::theme::Color,
    lane_sel: bool,
    jam_active: bool,
    zoomed: bool,
    theme: &Theme,
) {
    let hdr_staged =
        lane.staged_mute.is_some() || lane.staged_solo.is_some() || lane.staged_release;
    let (fill_top, fill_bot, border) = if hdr_staged {
        (
            theme.tint_surface(theme.accent.modulation, 0.72),
            theme.tint_surface(theme.accent.modulation, 0.28),
            theme.focus_ring(theme.accent.modulation),
        )
    } else if lane_sel {
        (
            theme.tint_surface(lane_col, 0.72),
            theme.tint_surface(lane_col, 0.28),
            theme.focus_ring(lane_col),
        )
    } else {
        (
            theme.surface.elevated,
            theme.surface.recessed,
            theme.border.subtle,
        )
    };
    if hdr_staged {
        dl.quad_full(
            hdr,
            QuadStyle::gradient(fill_top, fill_bot)
                .with_radius(theme.radii.badge)
                .with_emissive(theme.glow.active),
        );
        draw_dashed_rect_outline(dl, hdr, 1.2, border, 5.0, 3.0);
    } else {
        dl.quad_full(
            hdr,
            QuadStyle::gradient(fill_top, fill_bot)
                .with_radius(theme.radii.badge)
                .with_border(
                    border,
                    if lane_sel {
                        theme.stroke.focus
                    } else {
                        theme.stroke.hairline
                    },
                )
                .with_emissive(if lane_sel {
                    theme.glow.active
                } else {
                    theme.glow.none
                }),
        );
    }
    if hdr_staged || lane_sel {
        draw_glass_top_sheen(dl, hdr, 4.0, theme.glass.highlight);
    }
    dl.fill(
        Rect::new(hdr.x + 1.0, hdr.y + 3.0, 3.0, (hdr.h - 6.0).max(0.0)),
        if lane.muted {
            theme.text.muted
        } else {
            lane_col
        },
    );

    let kw = 18.0;
    let key_h = 16.0_f32.min((hdr.h - 4.0).max(12.0));
    let key_y = if zoomed || hdr.h >= 32.0 {
        hdr.y + 4.0
    } else {
        hdr.y + (hdr.h - key_h) * 0.5
    };
    let key_r = Rect::new(hdr.x + 6.0, key_y, kw, key_h);
    if let (true, Some(k)) = (jam_active, lane.key_char) {
        let (kbg, _, kfg) = theme.pill_colors(lane_col, true);
        dl.rounded(key_r, kbg, theme.radii.badge);
        dl.text(
            key_r,
            k.to_string(),
            theme.font.small,
            true,
            kfg,
            TextAlign::Center,
        );
    } else {
        let (kbg, _, kfg) = if lane_sel {
            theme.pill_colors(lane_col, false)
        } else {
            (
                theme.surface.elevated,
                theme.border.subtle,
                theme.text.muted,
            )
        };
        dl.rounded(key_r, kbg, theme.radii.badge);
        dl.text(
            key_r,
            format!("{}", lane_index + 1),
            theme.font.caption,
            lane_sel,
            kfg,
            TextAlign::Center,
        );
    }

    let badges = collect_lane_flag_badges(lane, theme);
    let badge_gap = if zoomed { 3.0 } else { 2.0 };
    let badge_h = if zoomed {
        16.0
    } else {
        14.0_f32.min((hdr.h - 4.0).max(11.0))
    };
    let name_h = if zoomed {
        17.0
    } else if hdr.h >= 32.0 {
        15.0
    } else {
        hdr.h
    };
    let name_y = if zoomed {
        hdr.y + 5.0
    } else if hdr.h >= 32.0 {
        hdr.y + 2.0
    } else {
        hdr.y
    };
    let badge_y = name_y + (name_h - badge_h) * 0.5;
    let total_badges_w: f32 = if badges.is_empty() {
        0.0
    } else {
        badges
            .iter()
            .map(|b| lane_flag_badge_width(b.label, zoomed))
            .sum::<f32>()
            + badge_gap * (badges.len() - 1) as f32
    };
    let right_pad = 3.0;
    let badges_start_x = (hdr.right() - right_pad - total_badges_w).max(key_r.right() + 2.0);
    if !badges.is_empty() {
        let mut bx = badges_start_x;
        for badge in &badges {
            let bw = lane_flag_badge_width(badge.label, zoomed);
            if bx + bw > hdr.right() - 1.0 {
                break;
            }
            let br = Rect::new(bx, badge_y, bw, badge_h);
            draw_lane_flag_badge(dl, br, badge, zoomed, theme);
            bx += bw + badge_gap;
        }
    }

    let text_x = key_r.right() + 4.0;
    let sub_w = (hdr.right() - text_x - right_pad).max(0.0);
    let name_right = if badges.is_empty() {
        hdr.right() - right_pad
    } else {
        badges_start_x - 3.0
    };
    let name_w = (name_right - text_x).max(0.0);
    let max_c = (name_w / theme.char_width(theme.font.small))
        .floor()
        .max(0.0) as usize;
    let name_color = if hdr_staged {
        theme.accent.modulation
    } else if lane.muted {
        theme.text.muted
    } else if lane_sel {
        theme.text.primary
    } else {
        theme.text.secondary
    };
    if name_w > 0.0 && max_c > 0 {
        dl.text(
            Rect::new(text_x, name_y, name_w, name_h),
            trim_label(&lane.lane_name, max_c),
            theme.font.small,
            hdr_staged || lane_sel,
            name_color,
            TextAlign::Left,
        );
    }

    if zoomed || hdr.h >= 32.0 {
        let count_str = if lane.total_launches == 0 {
            "empty".into()
        } else if zoomed && lane.total_launches > lane.launches.len() && !lane.launches.is_empty() {
            let first = lane.launches.first().map_or(1, |p| p.slot_num);
            let last = lane.launches.last().map_or(first, |p| p.slot_num);
            let lt = if lane.launch_window_start > 0 {
                "◀ "
            } else {
                ""
            };
            let rt = if lane.launch_window_start + lane.launches.len() < lane.total_launches {
                " ▶"
            } else {
                ""
            };
            format!("{lt}{first}–{last}/{}{rt}", lane.total_launches)
        } else {
            format!(
                "{} slot{}",
                lane.total_launches,
                if lane.total_launches == 1 { "" } else { "s" }
            )
        };
        let sub = if !lane.rack_name.is_empty()
            && lane.rack_name != "?"
            && !lane.rack_name.eq_ignore_ascii_case(&lane.lane_name)
        {
            format!("{} · {count_str}", lane.rack_name)
        } else {
            count_str
        };
        let sub_max = (sub_w / theme.char_width(theme.font.caption)) as usize;
        let sub_y = if zoomed { hdr.y + 24.0 } else { hdr.y + 17.0 };
        dl.text(
            Rect::new(text_x, sub_y, sub_w, (hdr.bottom() - sub_y - 2.0).max(11.0)),
            trim_label(&sub, sub_max),
            theme.font.caption,
            false,
            if lane_sel {
                theme.text.secondary
            } else {
                theme.text.muted
            },
            TextAlign::Left,
        );
    }
}

struct LaneFlagBadge {
    label: &'static str,
    accent: crate::theme::Color,
    staged: bool,
}

fn collect_lane_flag_badges(lane: &BankLaneGroup, theme: &Theme) -> Vec<LaneFlagBadge> {
    let mut badges = Vec::with_capacity(3);
    if let Some(next_muted) = lane.staged_mute {
        badges.push(LaneFlagBadge {
            label: if next_muted { "M" } else { "!M" },
            accent: if next_muted {
                theme.accent.alert
            } else {
                theme.accent.modulation
            },
            staged: true,
        });
    } else if lane.muted {
        badges.push(LaneFlagBadge {
            label: "M",
            accent: theme.accent.alert,
            staged: false,
        });
    }
    if let Some(next_solo) = lane.staged_solo {
        badges.push(LaneFlagBadge {
            label: if next_solo { "S" } else { "!S" },
            accent: if next_solo {
                theme.accent.warning_key
            } else {
                theme.accent.modulation
            },
            staged: true,
        });
    } else if lane.solo {
        badges.push(LaneFlagBadge {
            label: "S",
            accent: theme.accent.warning_key,
            staged: false,
        });
    }
    if lane.staged_release {
        badges.push(LaneFlagBadge {
            label: "REL",
            accent: theme.accent.alert,
            staged: true,
        });
    }
    badges
}

fn lane_flag_badge_width(label: &str, zoomed: bool) -> f32 {
    match label.len() {
        1 => {
            if zoomed {
                17.0
            } else {
                14.0
            }
        }
        2 => {
            if zoomed {
                22.0
            } else {
                19.0
            }
        }
        _ => {
            if zoomed {
                28.0
            } else {
                24.0
            }
        }
    }
}

fn draw_lane_flag_badge(
    dl: &mut DisplayList,
    rect: Rect,
    badge: &LaneFlagBadge,
    zoomed: bool,
    theme: &Theme,
) {
    let (fill, border, text_col) = theme.pill_colors(badge.accent, false);
    if badge.staged {
        dl.rounded(rect, fill, theme.radii.badge);
        draw_dashed_rect_outline(dl, rect, 1.0, theme.accent.modulation, 3.0, 2.0);
    } else {
        dl.panel(
            rect,
            fill,
            border,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.none,
        );
    }
    dl.text(
        rect,
        badge.label,
        if zoomed {
            theme.font.caption
        } else {
            theme.font.micro
        },
        true,
        text_col,
        TextAlign::Center,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_lane_part_cards(
    dl: &mut DisplayList,
    strip: Rect,
    lane_idx: usize,
    lane: &BankLaneGroup,
    lane_sel: bool,
    cursor_active: bool,
    selected_launch_idx: usize,
    part_scroll: Option<usize>,
    min_card_w: f32,
    max_card_w: f32,
    gap: f32,
    zoomed: bool,
    theme: &Theme,
) {
    if lane.launches.is_empty() {
        let empty_r = Rect::new(strip.x, strip.y, strip.w.min(max_card_w * 1.4), strip.h);
        dl.rounded(
            empty_r,
            theme.dimmed(theme.surface.recessed, theme.opacity.muted),
            theme.radii.badge,
        );
        draw_dashed_rect_outline(
            dl,
            empty_r,
            1.0,
            if lane_sel {
                theme.accent.focus
            } else {
                theme.border.subtle
            },
            4.0,
            3.0,
        );
        let msg = if lane_sel {
            "No parts assigned"
        } else {
            "(empty)"
        };
        let max_c = ((empty_r.w - 10.0).max(0.0) / theme.char_width(theme.font.small)) as usize;
        dl.text(
            empty_r.inset(6.0, 0.0),
            trim_label(msg, max_c),
            theme.font.small,
            lane_sel,
            if lane_sel {
                theme.accent.focus
            } else {
                theme.text.muted
            },
            TextAlign::Left,
        );
        return;
    }

    let clamped_cursor = selected_launch_idx.min(lane.total_launches.saturating_sub(1));
    let arrow_w = PART_ARROW_W;
    let (visible, has_left, has_right) = visible_part_slice(
        lane,
        lane_sel,
        selected_launch_idx,
        part_scroll,
        strip.w,
        min_card_w,
        gap,
    );

    let left_pad = if has_left { arrow_w } else { 0.0 };
    let right_pad = if has_right { arrow_w } else { 0.0 };
    let cards_x = strip.x + left_pad;
    let avail_w = (strip.w - left_pad - right_pad).max(24.0);
    let count = visible.len().max(1);
    let card_w = ((avail_w - gap * (count - 1) as f32) / count as f32).clamp(36.0, max_card_w);

    if has_left {
        dl.text(
            Rect::new(strip.x, strip.y, arrow_w, strip.h),
            "◀",
            theme.font.caption,
            lane_sel,
            if lane_sel {
                theme.accent.focus
            } else {
                theme.text.muted
            },
            TextAlign::Center,
        );
    }
    if has_right {
        dl.text(
            Rect::new(strip.right() - arrow_w, strip.y, arrow_w, strip.h),
            "▶",
            theme.font.caption,
            lane_sel,
            if lane_sel {
                theme.accent.focus
            } else {
                theme.text.muted
            },
            TextAlign::Center,
        );
    }

    for (idx, part) in visible.iter().enumerate() {
        let cx = cards_x + idx as f32 * (card_w + gap);
        let cr = Rect::new(cx, strip.y, card_w, strip.h);
        let slot_idx = part.slot_num.saturating_sub(1);
        let is_cur = cursor_active && lane_sel && slot_idx == clamped_cursor;
        draw_part_card(dl, cr, part, is_cur, zoomed, theme);
        dl.push_hit_rect(
            cr,
            HitTarget::Bank(BankHit::LaunchSlot { lane_idx, slot_idx }),
        );
    }
}

fn draw_part_card(
    dl: &mut DisplayList,
    cr: Rect,
    part: &BankLaunchEntry,
    is_cur: bool,
    zoomed: bool,
    theme: &Theme,
) {
    let (fill_top, fill_bot, border, glow, st_long, st_short, is_staged, emphasized) = if part
        .staged_launch
    {
        (
            theme.tint_surface(theme.accent.modulation, 0.78),
            theme.tint_surface(theme.accent.modulation, 0.30),
            theme.focus_ring(theme.accent.modulation),
            0.30,
            "◇ STAGED".to_string(),
            "◇STG".to_string(),
            true,
            true,
        )
    } else if part.staged_release {
        (
            theme.tint_surface(theme.accent.alert, 0.72),
            theme.tint_surface(theme.accent.alert, 0.28),
            theme.focus_ring(theme.accent.alert),
            0.26,
            "□ RELEASE".to_string(),
            "□REL".to_string(),
            true,
            true,
        )
    } else {
        match part.status {
            BankLaunchStatus::Overriding => (
                theme.tint_surface(theme.accent.override_bar, 0.78),
                theme.tint_surface(theme.accent.override_bar, 0.30),
                theme.focus_ring(theme.accent.override_bar),
                0.32,
                "▶ LIVE".to_string(),
                "▶LIVE".to_string(),
                false,
                true,
            ),
            BankLaunchStatus::Arranged => (
                theme.tint_surface(theme.accent.playhead, 0.65),
                theme.tint_surface(theme.accent.playhead, 0.24),
                theme.focus_ring(theme.accent.playhead),
                0.18,
                "▶ ARR".to_string(),
                "▶ARR".to_string(),
                false,
                true,
            ),
            BankLaunchStatus::PendingLaunch { bar } => (
                theme.tint_surface(theme.accent.warning_key, 0.78),
                theme.tint_surface(theme.accent.warning_key, 0.30),
                theme.focus_ring(theme.accent.warning_key),
                0.28,
                format!("◆ B{bar:02}"),
                format!("◆{bar}"),
                false,
                true,
            ),
            BankLaunchStatus::Idle => {
                let (top, bot, idle_border) = theme.card_surface(theme.accent.focus, false, is_cur);
                (
                    top,
                    bot,
                    if is_cur {
                        theme.focus_ring(theme.accent.focus)
                    } else {
                        idle_border
                    },
                    if is_cur { 0.14 } else { 0.0 },
                    "ready".to_string(),
                    String::new(),
                    false,
                    is_cur,
                )
            }
        }
    };

    let radius = if zoomed {
        theme.radii.pill
    } else {
        theme.radii.badge
    };
    let active_border = if is_cur {
        theme.focus_ring(theme.accent.focus)
    } else {
        border
    };
    if is_staged {
        dl.quad_full(
            cr,
            QuadStyle::gradient(fill_top, fill_bot)
                .with_radius(radius)
                .with_emissive(glow),
        );
        draw_dashed_rect_outline(
            dl,
            cr,
            if is_cur { 1.6 } else { 1.2 },
            active_border,
            5.0,
            3.0,
        );
    } else {
        dl.quad_full(
            cr,
            QuadStyle::gradient(fill_top, fill_bot)
                .with_radius(radius)
                .with_border(
                    active_border,
                    if is_cur {
                        theme.stroke.focus
                    } else {
                        theme.stroke.hairline
                    },
                )
                .with_emissive(glow),
        );
    }
    if emphasized {
        draw_glass_top_sheen(dl, cr, 4.0, theme.glass.highlight);
    }

    let phase_tag = format_phase_offset_badge(part.phase, part.offset_steps);
    let pad = 6.0;
    let inner_w = (cr.w - pad * 2.0).max(0.0);

    if cr.h >= 30.0 {
        let top_h = if zoomed { 19.0 } else { 15.0 };
        let top_y = cr.y + if zoomed { 5.0 } else { 2.0 };
        let max_c = (inner_w / theme.char_width(theme.font.small)) as usize;
        dl.text(
            Rect::new(cr.x + pad, top_y, inner_w, top_h),
            trim_label(&format!("{} {}", part.slot_num, part.node_name), max_c),
            theme.font.small,
            true,
            if is_cur {
                theme.accent.focus
            } else {
                theme.text.primary
            },
            TextAlign::Left,
        );

        let bot_y = top_y + top_h + if zoomed { 2.0 } else { 0.0 };
        let bot_h = (cr.bottom() - bot_y - 2.0).max(11.0);
        let status_lbl = if zoomed { &st_long } else { &st_short };
        let status_txt = if status_lbl.is_empty() {
            if let Some(pt) = &phase_tag {
                pt.as_str()
            } else {
                "ready"
            }
        } else {
            status_lbl.as_str()
        };
        let show_right_phase = zoomed && phase_tag.is_some() && !status_lbl.is_empty();
        let phase_w = if show_right_phase {
            let pt = phase_tag.as_deref().unwrap_or("");
            (pt.chars().count() as f32 * theme.char_width(theme.font.caption) + 4.0)
                .min(inner_w * 0.45)
        } else {
            0.0
        };
        let st_max = ((inner_w - phase_w).max(0.0) / theme.char_width(theme.font.caption)) as usize;
        dl.text(
            Rect::new(cr.x + pad, bot_y, (inner_w - phase_w).max(0.0), bot_h),
            trim_label(status_txt, st_max),
            theme.font.caption,
            is_staged || part.status != BankLaunchStatus::Idle,
            if !is_staged && part.status == BankLaunchStatus::Idle {
                theme.text.muted
            } else {
                border
            },
            TextAlign::Left,
        );
        if let (true, Some(pt)) = (show_right_phase, phase_tag.as_deref()) {
            dl.text(
                Rect::new(cr.right() - pad - phase_w, bot_y, phase_w, bot_h),
                pt,
                theme.font.caption,
                false,
                theme.text.secondary,
                TextAlign::Right,
            );
        }
    } else {
        let badge = if !st_short.is_empty() {
            Some((st_short.as_str(), border))
        } else {
            phase_tag.as_deref().map(|t| (t, theme.text.muted))
        };
        let badge_w = badge.map_or(0.0, |(txt, _)| {
            (txt.chars().count() as f32 * theme.char_width(theme.font.caption) + 4.0)
                .min(inner_w * 0.45)
        });
        let name_w = (inner_w - badge_w).max(0.0);
        let max_c = (name_w / theme.char_width(theme.font.small)) as usize;
        dl.text(
            Rect::new(cr.x + pad, cr.y, name_w, cr.h),
            trim_label(&format!("{} {}", part.slot_num, part.node_name), max_c),
            theme.font.small,
            is_cur || part.status != BankLaunchStatus::Idle,
            if is_cur {
                theme.accent.focus
            } else {
                theme.text.primary
            },
            TextAlign::Left,
        );
        if let Some((txt, col)) = badge {
            dl.text(
                Rect::new(cr.right() - pad - badge_w, cr.y, badge_w, cr.h),
                txt,
                theme.font.caption,
                true,
                col,
                TextAlign::Right,
            );
        }
    }
}

fn visible_part_slice(
    lane: &BankLaneGroup,
    lane_sel: bool,
    selected_launch_idx: usize,
    part_scroll: Option<usize>,
    strip_w: f32,
    min_card_w: f32,
    gap: f32,
) -> (&[BankLaunchEntry], bool, bool) {
    let clamped_cursor = selected_launch_idx.min(lane.total_launches.saturating_sub(1));
    let focus_local = if lane_sel {
        lane.launches
            .iter()
            .position(|p| p.slot_num.saturating_sub(1) == clamped_cursor)
            .unwrap_or(0)
    } else {
        lane.launches
            .iter()
            .position(|p| {
                p.staged_launch
                    || p.staged_release
                    || matches!(
                        p.status,
                        BankLaunchStatus::PendingLaunch { .. }
                            | BankLaunchStatus::Overriding
                            | BankLaunchStatus::Arranged
                    )
            })
            .unwrap_or(0)
    };
    let fit_slots = slot_capacity(strip_w, min_card_w, gap, lane.total_launches);
    let max_local = lane.launches.len().saturating_sub(fit_slots);
    let local_start = if let Some(scroll) = part_scroll {
        scroll
            .saturating_sub(lane.launch_window_start)
            .min(max_local)
    } else {
        centered_window_start(focus_local, lane.launches.len(), fit_slots)
    };
    let visible = &lane.launches[local_start..(local_start + fit_slots).min(lane.launches.len())];
    let has_left = lane.launch_window_start + local_start > 0;
    let has_right = lane.launch_window_start + local_start + visible.len() < lane.total_launches;
    (visible, has_left, has_right)
}

struct SectionPillLayout {
    index: usize,
    label: String,
    x_offset: f32,
    width: f32,
}

struct SectionRowsWindow {
    first_row: usize,
    total_rows: usize,
    rows: Vec<Vec<SectionPillLayout>>,
    range_label: Option<String>,
}

impl SectionRowsWindow {
    fn height(&self) -> f32 {
        if self.rows.is_empty() {
            return 0.0;
        }
        SECTION_HEADER
            + self.rows.len() as f32 * PILL_H
            + self.rows.len().saturating_sub(1) as f32 * PILL_GAP
            + 8.0
    }
}

/// Lay out all section pills into logical rows inside `inner_w`, choose a visible page of up
/// to `max_rows` rows (2 in split view, up to 3 when zoomed) containing the staged/queued/active
/// section (or honoring an explicit `section_scroll` row offset), and format a right-aligned
/// overflow range indicator when sections span multiple pages.
fn paginate_section_pills(
    sections: &[BankSectionItem],
    jam_active: bool,
    section_scroll: Option<usize>,
    inner_w: f32,
    char_w: f32,
    max_rows: usize,
) -> SectionRowsWindow {
    if sections.is_empty() || max_rows == 0 {
        return SectionRowsWindow {
            first_row: 0,
            total_rows: 0,
            rows: Vec::new(),
            range_label: None,
        };
    }

    let pill_gap = 4.0;
    let max_pw = (inner_w * 0.48).max(44.0).min(inner_w);
    let min_pw = 44.0_f32.min(max_pw);

    let mut all_rows: Vec<Vec<SectionPillLayout>> = Vec::new();
    let mut current_row: Vec<SectionPillLayout> = Vec::new();
    let mut sx = 0.0_f32;

    for (index, sec) in sections.iter().enumerate() {
        let key_prefix = match sec.key_char {
            Some(k) if jam_active => format!("{k} "),
            _ => String::new(),
        };
        let staged_prefix = if sec.staged { "◇ " } else { "" };
        // How often the section is placed: nothing for once, `×3`, or `–` for never.
        let placed = match sec.placed {
            0 => " –".to_string(),
            1 => String::new(),
            n => format!(" ×{n}"),
        };
        let label = format!(
            "{staged_prefix}{key_prefix}{}{placed}",
            trim_label(&sec.name, 10)
        );
        let pw = (label.chars().count() as f32 * char_w + 14.0).clamp(min_pw, max_pw);
        if !current_row.is_empty() && sx + pw > inner_w {
            all_rows.push(std::mem::take(&mut current_row));
            sx = 0.0;
        }
        current_row.push(SectionPillLayout {
            index,
            label,
            x_offset: sx,
            width: pw,
        });
        sx += pw + pill_gap;
    }
    if !current_row.is_empty() {
        all_rows.push(current_row);
    }

    let start_row = if let Some(scroll_row) = section_scroll {
        scroll_row.min(all_rows.len().saturating_sub(max_rows))
    } else {
        let focus_section = sections
            .iter()
            .position(|s| s.staged)
            .or_else(|| sections.iter().position(|s| s.queued))
            .or_else(|| sections.iter().position(|s| s.active));
        let focus_row = focus_section
            .and_then(|sec_idx| {
                all_rows
                    .iter()
                    .position(|row| row.iter().any(|pill| pill.index == sec_idx))
            })
            .unwrap_or(0);
        (focus_row / max_rows) * max_rows
    };
    let total_rows = all_rows.len();
    let end_row = (start_row + max_rows).min(all_rows.len());
    let has_prev = start_row > 0;
    let has_next = end_row < all_rows.len();

    let visible_rows: Vec<Vec<SectionPillLayout>> = all_rows
        .into_iter()
        .skip(start_row)
        .take(end_row - start_row)
        .collect();

    let range_label = if has_prev || has_next {
        let first_num = visible_rows
            .first()
            .and_then(|r| r.first())
            .map_or(1, |p| p.index + 1);
        let last_num = visible_rows
            .last()
            .and_then(|r| r.last())
            .map_or(first_num, |p| p.index + 1);
        let lt = if has_prev { "◀ " } else { "" };
        let rt = if has_next { " ▶" } else { "" };
        let span = if first_num == last_num {
            format!("{first_num}")
        } else {
            format!("{first_num}–{last_num}")
        };
        Some(format!("{lt}{span} / {}{rt}", sections.len()))
    } else {
        None
    };

    SectionRowsWindow {
        first_row: start_row,
        total_rows,
        rows: visible_rows,
        range_label,
    }
}

fn format_phase_offset_badge(phase: PhaseMode, offset_steps: i32) -> Option<String> {
    match (phase, offset_steps) {
        (PhaseMode::Song, 0) => None,
        (PhaseMode::Section, 0) => Some("SEC".into()),
        (PhaseMode::Restart, 0) => Some("RST".into()),
        (PhaseMode::Song, off) => Some(format!("{off:+}s")),
        (PhaseMode::Section, off) => Some(format!("SEC {off:+}s")),
        (PhaseMode::Restart, off) => Some(format!("RST {off:+}s")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::BankPatternItem;

    fn sample_part(slot: usize, name: &str, status: BankLaunchStatus) -> BankLaunchEntry {
        BankLaunchEntry {
            slot_num: slot,
            node_id: slot as u64,
            node_name: name.into(),
            phase: PhaseMode::Song,
            offset_steps: 0,
            status,
            staged_launch: false,
            staged_release: false,
        }
    }

    fn sample_lane(id: u64, key: char, name: &str, parts: Vec<BankLaunchEntry>) -> BankLaneGroup {
        let total = parts.len();
        BankLaneGroup {
            lane_id: id,
            lane_name: name.into(),
            rack_id: id,
            rack_name: name.into(),
            key_char: Some(key),
            muted: false,
            solo: false,
            staged_mute: None,
            staged_solo: None,
            staged_release: false,
            total_launches: total,
            launch_window_start: 0,
            launches: parts,
        }
    }

    fn sample_bank_view(zoomed: bool, lanes: Vec<BankLaneGroup>) -> BankDeckView {
        BankDeckView {
            zoom: ListZoom::default(),
            zoomed,
            jam_active: false,
            staging_count: None,
            selected_lane_idx: 0,
            selected_launch_idx: 0,
            section_scroll: 0,
            section_follow_active: true,
            part_scroll: 0,
            part_follow_selection: true,
            material_scroll: 0,
            material_follow_selection: true,
            lane_scroll: 0,
            lane_follow_selection: true,
            section_bank: 0,
            section_bank_count: 1,
            sections: Vec::new(),
            lanes,
            patterns: vec![BankPatternItem {
                normalized_values: false,
                id: 1,
                name: "Lead Hook".into(),
                named: true,
                kind_label: "Notes".into(),
                kind_summary: "Notes".into(),
                bypassed: false,
                period: 16,
                pointer_count: 2,
                pointer_badge: Some("×2".into()),
                selected: true,
                unused: false,
            }],
            total_patterns: 1,
            search_query: None,
        }
    }

    #[test]
    fn format_phase_offset_badge_covers_all_phase_and_offset_combinations() {
        assert_eq!(format_phase_offset_badge(PhaseMode::Song, 0), None);
        assert_eq!(
            format_phase_offset_badge(PhaseMode::Restart, 0).as_deref(),
            Some("RST")
        );
        assert_eq!(
            format_phase_offset_badge(PhaseMode::Song, 4).as_deref(),
            Some("+4s")
        );
        assert_eq!(
            format_phase_offset_badge(PhaseMode::Song, -2).as_deref(),
            Some("-2s")
        );
        assert_eq!(
            format_phase_offset_badge(PhaseMode::Restart, 8).as_deref(),
            Some("RST +8s")
        );
        assert_eq!(
            format_phase_offset_badge(PhaseMode::Restart, -4).as_deref(),
            Some("RST -4s")
        );
    }

    #[test]
    fn visible_part_slice_scrolls_around_cursor_or_active_part_and_reports_edges() {
        let mut parts: Vec<BankLaunchEntry> = (1..=10)
            .map(|i| sample_part(i, &format!("P{i}"), BankLaunchStatus::Idle))
            .collect();
        parts[7].status = BankLaunchStatus::Overriding;
        let lane = sample_lane(1, 'q', "Lead", parts);

        // Wide strip fits all 10 cards with no scroll arrows.
        let (all, left, right) = visible_part_slice(&lane, true, 0, None, 1200.0, 80.0, 4.0);
        assert_eq!(all.len(), 10);
        assert!(!left && !right);

        // Narrow strip (280 px, min 80 + gap 4 -> fits 3 cards after 24 px arrow reserve).
        let (start_vis, l0, r0) = visible_part_slice(&lane, true, 0, None, 280.0, 80.0, 4.0);
        assert!(!l0 && r0);
        assert_eq!(start_vis.first().unwrap().slot_num, 1);

        let (mid_vis, lm, rm) = visible_part_slice(&lane, true, 5, None, 280.0, 80.0, 4.0);
        assert!(lm && rm);
        assert!(mid_vis.iter().any(|p| p.slot_num == 6));

        let (end_vis, le, re) = visible_part_slice(&lane, true, 9, None, 280.0, 80.0, 4.0);
        assert!(le && !re);
        assert_eq!(end_vis.last().unwrap().slot_num, 10);

        // Unselected lane centers on active Overriding part (slot 8) instead of cursor 0.
        let (unsel_vis, lu, ru) = visible_part_slice(&lane, false, 0, None, 280.0, 80.0, 4.0);
        assert!(lu && ru);
        assert!(unsel_vis.iter().any(|p| p.slot_num == 8));

        // Explicit horizontal scroll override pans part cards without changing `selected_launch_idx`.
        let (panned_vis, lp, rp) = visible_part_slice(&lane, true, 0, Some(4), 280.0, 80.0, 4.0);
        assert!(lp && rp);
        assert_eq!(panned_vis.first().unwrap().slot_num, 5);

        // Pre-windowed lane (`launch_window_start > 0` / `total_launches > len`) still reports outer edges.
        let mut windowed = sample_lane(
            2,
            'w',
            "Bass",
            vec![
                sample_part(5, "P5", BankLaunchStatus::Idle),
                sample_part(6, "P6", BankLaunchStatus::Idle),
            ],
        );
        windowed.launch_window_start = 4;
        windowed.total_launches = 12;
        let (_, wl, wr) = visible_part_slice(&windowed, true, 4, None, 400.0, 80.0, 4.0);
        assert!(wl && wr);
    }

    #[test]
    fn compact_vs_zoomed_card_height_threshold_and_phase_badge_layout() {
        let theme = Theme::cadence_dark();
        let mut p1 = sample_part(1, "Drop Lead", BankLaunchStatus::Overriding);
        p1.phase = PhaseMode::Restart;
        p1.offset_steps = 4;
        let lane = sample_lane(1, 'q', "Lead", vec![p1]);

        // Zoomed full-screen matrix (row_h = 56 -> card_h = 50 >= 30): 2-line layout with long status + right phase tag.
        let zoomed_view = sample_bank_view(true, vec![lane.clone()]);
        let mut dl_zoom = DisplayList::new(1100.0, 520.0, 1.0);
        draw_bank(
            &mut dl_zoom,
            Rect::new(0.0, 0.0, 1100.0, 520.0),
            &zoomed_view,
            true,
            UiModeKind::Normal,
            &theme,
        );
        assert_eq!(dl_zoom.current_clip(), dl_zoom.viewport);
        assert!(dl_zoom.base.texts.iter().any(|t| t.text == "▶ LIVE"));
        assert!(dl_zoom
            .base
            .texts
            .iter()
            .any(|t| t.text == "RST +4s" && t.align == TextAlign::Right));

        // Compact narrow sidebar Bank (area.w = 320 -> row_h = 26 -> card_h = 22 < 30):
        // single-line card layout with compact status badge `▶LIVE` aligned right on the same row,
        // while simultaneously rendering the Material library below.
        let compact_view = sample_bank_view(false, vec![lane]);
        let mut dl_compact = DisplayList::new(320.0, 460.0, 1.0);
        draw_bank(
            &mut dl_compact,
            Rect::new(0.0, 0.0, 320.0, 460.0),
            &compact_view,
            true,
            UiModeKind::Normal,
            &theme,
        );
        assert_eq!(dl_compact.current_clip(), dl_compact.viewport);
        let title_txt = dl_compact
            .base
            .texts
            .iter()
            .find(|t| t.text.contains("Drop"))
            .expect("compact part card title");
        let badge_txt = dl_compact
            .base
            .texts
            .iter()
            .find(|t| t.text == "▶LIVE")
            .expect("compact single-line status badge");
        assert!(
            (title_txt.rect.y - badge_txt.rect.y).abs() < 0.5,
            "compact card (< 30 px tall) must place title and status badge on a single line"
        );
        assert!(
            dl_compact
                .base
                .texts
                .iter()
                .any(|t| t.text.contains("Lead Hook")),
            "dual-live Bank must render Launch and Material panes simultaneously"
        );
    }

    #[test]
    fn empty_lane_rows_and_tiny_viewports_balance_clip_stack() {
        let theme = Theme::cadence_dark();
        let lanes = vec![
            sample_lane(1, 'q', "Drums", Vec::new()),
            sample_lane(2, 'w', "Bass", Vec::new()),
        ];
        let view = sample_bank_view(true, lanes);
        let mut dl = DisplayList::new(960.0, 400.0, 1.0);
        draw_bank(
            &mut dl,
            Rect::new(0.0, 0.0, 960.0, 400.0),
            &view,
            true,
            UiModeKind::Normal,
            &theme,
        );
        assert_eq!(dl.current_clip(), dl.viewport);
        assert!(dl
            .base
            .texts
            .iter()
            .any(|t| t.text.contains("No parts assigned")));
        assert!(dl.base.texts.iter().any(|t| t.text == "(empty)"));

        // Zero lanes in zoomed view renders clean empty-lanes prompt and balances clips.
        let mut zero_lanes = sample_bank_view(true, Vec::new());
        zero_lanes.patterns.clear();
        zero_lanes.total_patterns = 0;
        let mut dl_zero = DisplayList::new(960.0, 400.0, 1.0);
        draw_bank(
            &mut dl_zero,
            Rect::new(0.0, 0.0, 960.0, 400.0),
            &zero_lanes,
            true,
            UiModeKind::Normal,
            &theme,
        );
        assert_eq!(dl_zero.current_clip(), dl_zero.viewport);
        assert!(dl_zero
            .base
            .texts
            .iter()
            .any(|t| t.text.contains("No lanes yet")));

        // Tiny area early-return and empty material state both leave clip stack balanced.
        let mut dl_tiny = DisplayList::new(60.0, 40.0, 1.0);
        draw_bank(
            &mut dl_tiny,
            Rect::new(0.0, 0.0, 60.0, 40.0),
            &view,
            true,
            UiModeKind::Normal,
            &theme,
        );
        assert_eq!(dl_tiny.current_clip(), dl_tiny.viewport);

        let mut empty_mat = sample_bank_view(false, Vec::new());
        empty_mat.patterns.clear();
        empty_mat.total_patterns = 0;
        let mut dl_mat = DisplayList::new(320.0, 360.0, 1.0);
        draw_bank(
            &mut dl_mat,
            Rect::new(0.0, 0.0, 320.0, 360.0),
            &empty_mat,
            true,
            UiModeKind::Normal,
            &theme,
        );
        assert_eq!(dl_mat.current_clip(), dl_mat.viewport);
        assert!(dl_mat
            .base
            .texts
            .iter()
            .any(|t| t.text.contains("No material yet")));
    }

    #[test]
    fn bank_lane_outside_active_key_bank_renders_numeric_index_badge() {
        let lanes: Vec<BankLaneGroup> = (0..11)
            .map(|i| {
                let mut lane = sample_lane(
                    i as u64 + 1,
                    'q',
                    &format!("Lane {}", i + 1),
                    vec![sample_part(1, "Loop", BankLaunchStatus::Idle)],
                );
                lane.key_char = if i < 10 {
                    Some(cadence_app::LANE_KEYS[i])
                } else {
                    None
                };
                lane
            })
            .collect();
        let mut view = sample_bank_view(true, lanes);
        view.selected_lane_idx = 10;

        let theme = Theme::cadence_dark();
        let mut dl = DisplayList::new(960.0, 540.0, 1.0);
        draw_bank(
            &mut dl,
            Rect::new(0.0, 0.0, 960.0, 540.0),
            &view,
            true,
            UiModeKind::Normal,
            &theme,
        );
        assert_eq!(dl.current_clip(), dl.viewport);
        assert!(
            dl.base.texts.iter().any(|t| t.text == "11"),
            "lane outside active key bank should display its 1-based numeric index badge"
        );
        assert!(dl.base.texts.iter().any(|t| t.text.contains("Lane 11")));
    }

    fn sample_sections(count: usize, active_idx: Option<usize>) -> Vec<BankSectionItem> {
        (0..count)
            .map(|i| BankSectionItem {
                instance: None,
                key_char: cadence_app::SECTION_KEYS.get(i).copied(),
                name: format!("Sec {:02}", i + 1),
                start_bar: Some(i * 4 + 1),
                placed: 1,
                bars: 4,
                active: active_idx == Some(i),
                queued: false,
                staged: false,
            })
            .collect()
    }

    #[test]
    fn bank_sections_paginate_fourteen_sections_and_scroll_active_seven_and_fourteen_into_view() {
        let theme = Theme::cadence_dark();
        let lane = sample_lane(
            1,
            'q',
            "Lead",
            vec![sample_part(1, "Hook", BankLaunchStatus::Idle)],
        );

        // Split view width where 14 clean section pills (`Sec 01` .. `Sec 14`, without `⌥` clutter)
        // wrap into 5 rows (3 pills per row on rows 0..4, 2 pills on row 4), showing 2 rows per page:
        // page 1 = 1..6, page 2 = 7..12, page 3 = 13..14.
        let area = Rect::new(0.0, 0.0, 210.0, 460.0);

        let render_sections = |sections: Vec<BankSectionItem>, zoomed: bool, rect: Rect| {
            let mut view = sample_bank_view(zoomed, vec![lane.clone()]);
            view.sections = sections;
            let mut dl = DisplayList::new(rect.w, rect.h, 1.0);
            draw_bank(&mut dl, rect, &view, true, UiModeKind::Normal, &theme);
            assert_eq!(dl.current_clip(), dl.viewport);
            dl
        };

        // Page 1 (active section #1): shows Sec 01..Sec 06 and right-aligned `1–6 / 14 ▶`.
        let dl_p1 = render_sections(sample_sections(14, Some(0)), false, area);
        assert!(dl_p1.base.texts.iter().any(|t| t.text.contains("Sec 01")));
        assert!(dl_p1.base.texts.iter().any(|t| t.text.contains("Sec 06")));
        assert!(!dl_p1.base.texts.iter().any(|t| t.text.contains("Sec 07")));
        assert!(
            !dl_p1.base.texts.iter().any(|t| t.text.contains('⌥')),
            "Normal-mode section pills and headers must not emit ⌥ prefixes"
        );
        assert!(
            dl_p1
                .base
                .texts
                .iter()
                .any(|t| t.text == "1–6 / 14 ▶" && t.align == TextAlign::Right),
            "page 1 range indicator missing: {:?}",
            dl_p1.base.texts.iter().map(|t| &t.text).collect::<Vec<_>>()
        );

        // Page 2 (active section #7): scrolls Sec 07 into view with `◀ 7–12 / 14 ▶`.
        let dl_p2 = render_sections(sample_sections(14, Some(6)), false, area);
        assert!(dl_p2.base.texts.iter().any(|t| t.text.contains("Sec 07")));
        assert!(dl_p2.base.texts.iter().any(|t| t.text.contains("Sec 12")));
        assert!(!dl_p2.base.texts.iter().any(|t| t.text.contains("Sec 01")));
        assert!(!dl_p2.base.texts.iter().any(|t| t.text.contains("Sec 14")));
        assert!(
            dl_p2
                .base
                .texts
                .iter()
                .any(|t| t.text == "◀ 7–12 / 14 ▶" && t.align == TextAlign::Right),
            "page 2 range indicator missing: {:?}",
            dl_p2.base.texts.iter().map(|t| &t.text).collect::<Vec<_>>()
        );

        // Page 3 (active section #14): scrolls Sec 14 into view with `◀ 13–14 / 14`.
        let dl_p3 = render_sections(sample_sections(14, Some(13)), false, area);
        assert!(dl_p3.base.texts.iter().any(|t| t.text.contains("Sec 13")));
        assert!(dl_p3.base.texts.iter().any(|t| t.text.contains("Sec 14")));
        assert!(!dl_p3.base.texts.iter().any(|t| t.text.contains("Sec 12")));
        assert!(
            dl_p3
                .base
                .texts
                .iter()
                .any(|t| t.text == "◀ 13–14 / 14" && t.align == TextAlign::Right),
            "page 3 range indicator missing: {:?}",
            dl_p3.base.texts.iter().map(|t| &t.text).collect::<Vec<_>>()
        );

        // Queued & staged sections take scroll focus over an active section on another page.
        let mut staged_sections = sample_sections(14, Some(0));
        staged_sections[6].queued = true;
        let dl_queued = render_sections(staged_sections.clone(), false, area);
        assert!(dl_queued
            .base
            .texts
            .iter()
            .any(|t| t.text.contains("Sec 07")));
        assert!(dl_queued
            .base
            .texts
            .iter()
            .any(|t| t.text == "◀ 7–12 / 14 ▶" && t.align == TextAlign::Right));

        staged_sections[13].staged = true;
        let dl_staged = render_sections(staged_sections, false, area);
        assert!(dl_staged
            .base
            .texts
            .iter()
            .any(|t| t.text.contains("Sec 14")));
        assert!(dl_staged
            .base
            .texts
            .iter()
            .any(|t| t.text == "◀ 13–14 / 14" && t.align == TextAlign::Right));

        // Zoomed view allows up to 3 rows per page (so 9 sections fit on page 1 at this width).
        let zoom_rect = Rect::new(0.0, 0.0, 210.0, 520.0);
        let dl_zoom_p1 = render_sections(sample_sections(14, Some(0)), true, zoom_rect);
        assert!(dl_zoom_p1
            .base
            .texts
            .iter()
            .any(|t| t.text.contains("Sec 09")));
        assert!(
            dl_zoom_p1
                .base
                .texts
                .iter()
                .any(|t| t.text == "1–9 / 14 ▶" && t.align == TextAlign::Right),
            "zoomed 3-row page 1 range indicator missing: {:?}",
            dl_zoom_p1
                .base
                .texts
                .iter()
                .map(|t| &t.text)
                .collect::<Vec<_>>()
        );

        // When all sections fit within the visible rows, no overflow range label is emitted.
        let dl_small = render_sections(sample_sections(4, Some(1)), false, area);
        assert!(!dl_small.base.texts.iter().any(|t| t.text.contains(" / 4")));
        assert!(
            !dl_small
                .base
                .texts
                .iter()
                .any(|t| t.text.starts_with('B') && t.text.contains('/')),
            "single-bank sections header must not emit a multi-bank badge"
        );
    }

    #[test]
    fn bank_sections_header_shows_multi_bank_badge_outside_jam_hud() {
        let theme = Theme::cadence_dark();
        let lane = sample_lane(
            1,
            'q',
            "Lead",
            vec![sample_part(1, "Hook", BankLaunchStatus::Idle)],
        );
        let area = Rect::new(0.0, 0.0, 320.0, 460.0);

        // Bank 1 of 2 (10 sections visible in active bank slice, 2 banks total).
        let mut b1 = sample_bank_view(false, vec![lane.clone()]);
        b1.sections = sample_sections(10, Some(0));
        b1.section_bank = 0;
        b1.section_bank_count = 2;
        let mut dl_b1 = DisplayList::new(area.w, area.h, 1.0);
        draw_bank(&mut dl_b1, area, &b1, true, UiModeKind::Normal, &theme);
        assert_eq!(dl_b1.current_clip(), dl_b1.viewport);
        assert!(
            dl_b1
                .base
                .texts
                .iter()
                .any(|t| t.text == "B1/2" && t.align == TextAlign::Center),
            "expected B1/2 badge in SECTIONS header, got: {:?}",
            dl_b1.base.texts.iter().map(|t| &t.text).collect::<Vec<_>>()
        );

        // Bank 2 of 2 (4 remaining sections in Bank 2 slice).
        let mut b2 = sample_bank_view(false, vec![lane]);
        b2.sections = sample_sections(4, Some(1));
        b2.section_bank = 1;
        b2.section_bank_count = 2;
        let mut dl_b2 = DisplayList::new(area.w, area.h, 1.0);
        draw_bank(&mut dl_b2, area, &b2, true, UiModeKind::Normal, &theme);
        assert_eq!(dl_b2.current_clip(), dl_b2.viewport);
        assert!(
            dl_b2
                .base
                .texts
                .iter()
                .any(|t| t.text == "B2/2" && t.align == TextAlign::Center),
            "expected B2/2 badge in SECTIONS header, got: {:?}",
            dl_b2.base.texts.iter().map(|t| &t.text).collect::<Vec<_>>()
        );
    }

    #[test]
    fn bank_launch_lane_mute_solo_and_staged_badges_never_truncate_on_narrow_sidebar() {
        let theme = Theme::cadence_dark();
        let mut kick = sample_lane(
            1,
            'q',
            "Kick",
            vec![sample_part(1, "4x4", BankLaunchStatus::Idle)],
        );
        kick.muted = true;

        let mut bass = sample_lane(
            2,
            'w',
            "Bass",
            vec![sample_part(1, "Sub", BankLaunchStatus::Idle)],
        );
        bass.solo = true;

        let mut synth = sample_lane(
            3,
            'e',
            "Long Synth Lead",
            vec![sample_part(1, "Hook", BankLaunchStatus::Idle)],
        );
        synth.muted = true;
        synth.solo = true;

        let mut drums = sample_lane(
            4,
            'r',
            "Drums",
            vec![sample_part(1, "Kit", BankLaunchStatus::Overriding)],
        );
        drums.staged_release = true;

        let lanes = vec![kick, bass, synth, drums];

        // Compact narrow right sidebar (296 px) and zoomed full-screen Launchpad Matrix (1100 px).
        for (zoomed, area) in [
            (false, Rect::new(0.0, 0.0, 296.0, 480.0)),
            (true, Rect::new(0.0, 0.0, 1100.0, 520.0)),
        ] {
            let view = sample_bank_view(zoomed, lanes.clone());
            let mut dl = DisplayList::new(area.w, area.h, 1.0);
            draw_bank(&mut dl, area, &view, true, UiModeKind::Normal, &theme);
            assert_eq!(dl.current_clip(), dl.viewport);

            // Never emit truncated bracket flags like `Kick […` or `Bass […`.
            assert!(
                !dl.base.texts.iter().any(|t| t.text.contains('[')),
                "unexpected truncated bracket flag zoomed={zoomed}: {:?}",
                dl.base.texts.iter().map(|t| &t.text).collect::<Vec<_>>()
            );

            // Crisp right-aligned M, S, and REL badge pills are rendered intact.
            let m_badges: Vec<_> = dl
                .base
                .texts
                .iter()
                .filter(|t| t.text == "M" && t.align == TextAlign::Center)
                .collect();
            let s_badges: Vec<_> = dl
                .base
                .texts
                .iter()
                .filter(|t| t.text == "S" && t.align == TextAlign::Center)
                .collect();
            let rel_badges: Vec<_> = dl
                .base
                .texts
                .iter()
                .filter(|t| t.text == "REL" && t.align == TextAlign::Center)
                .collect();
            assert_eq!(m_badges.len(), 2, "expected 2 M badges (Kick + Synth)");
            assert_eq!(s_badges.len(), 2, "expected 2 S badges (Bass + Synth)");
            assert_eq!(rel_badges.len(), 1, "expected 1 REL badge (Drums)");

            // Short lane names (`Kick`, `Bass`) still fit intact next to their badge.
            assert!(dl.base.texts.iter().any(|t| t.text == "Kick"));
            assert!(dl.base.texts.iter().any(|t| t.text == "Bass"));

            // Every lane name ends strictly to the left of its row's M/S badge.
            let kick_name = dl
                .base
                .texts
                .iter()
                .find(|t| t.text == "Kick")
                .expect("Kick lane name");
            let kick_m = m_badges
                .iter()
                .find(|b| (b.rect.y - kick_name.rect.y).abs() < 6.0)
                .expect("Kick M badge on same row");
            assert!(
                kick_name.rect.right() <= kick_m.rect.x,
                "lane name must not overlap its M badge: name={:?}, badge={:?}",
                kick_name.rect,
                kick_m.rect
            );
        }
    }

    #[test]
    fn bank_emits_vertical_scrollbars_when_lanes_or_material_overflow() {
        let theme = Theme::cadence_dark();
        let expected_track = theme.meter.track_bg.to_linear();
        let expected_thumb = theme
            .dimmed(theme.accent.focus, theme.opacity.prominent)
            .to_linear();

        let many_lanes: Vec<BankLaneGroup> = (0..12)
            .map(|i| {
                sample_lane(
                    i as u64 + 1,
                    'q',
                    &format!("Lane {}", i + 1),
                    vec![sample_part(1, "Part", BankLaunchStatus::Idle)],
                )
            })
            .collect();
        let mut view = sample_bank_view(true, many_lanes);
        view.selected_lane_idx = 5;
        let area = Rect::new(0.0, 0.0, 720.0, 260.0);
        let mut dl_lanes = DisplayList::new(area.w, area.h, 1.0);
        draw_bank(&mut dl_lanes, area, &view, true, UiModeKind::Normal, &theme);
        assert_eq!(dl_lanes.current_clip(), dl_lanes.viewport);
        assert!(
            dl_lanes
                .base
                .quads
                .iter()
                .any(|q| (q.rect[2] - 3.5).abs() < 0.01 && q.color_top == expected_track),
            "overflowing Launchpad lanes must emit vertical scrollbar track"
        );
        assert!(
            dl_lanes
                .base
                .quads
                .iter()
                .any(|q| (q.rect[2] - 3.5).abs() < 0.01 && q.color_top == expected_thumb),
            "overflowing Launchpad lanes must emit vertical scrollbar thumb"
        );

        let mut mat_view = sample_bank_view(false, Vec::new());
        mat_view.patterns = (0..14)
            .map(|i| BankPatternItem {
                normalized_values: false,
                id: i as u64 + 1,
                name: format!("Pattern {:02}", i + 1),
                named: true,
                kind_label: "Notes".into(),
                kind_summary: "Notes".into(),
                bypassed: false,
                period: 16,
                pointer_count: 1,
                pointer_badge: None,
                selected: i == 6,
                unused: false,
            })
            .collect();
        mat_view.total_patterns = mat_view.patterns.len();
        let mat_area = Rect::new(0.0, 0.0, 320.0, 280.0);
        let mut dl_mat = DisplayList::new(mat_area.w, mat_area.h, 1.0);
        draw_bank(
            &mut dl_mat,
            mat_area,
            &mat_view,
            true,
            UiModeKind::Normal,
            &theme,
        );
        assert_eq!(dl_mat.current_clip(), dl_mat.viewport);
        assert!(
            dl_mat
                .base
                .quads
                .iter()
                .any(|q| (q.rect[2] - 3.5).abs() < 0.01 && q.color_top == expected_track),
            "overflowing Material library must emit vertical scrollbar track"
        );
        assert!(
            dl_mat
                .base
                .quads
                .iter()
                .any(|q| (q.rect[2] - 3.5).abs() < 0.01 && q.color_top == expected_thumb),
            "overflowing Material library must emit vertical scrollbar thumb"
        );
    }
}
