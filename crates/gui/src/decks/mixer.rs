//! GPU Mixer console deck: vertical channel strips with 32-bit float `-60..+6 dBFS`
//! stereo peak/RMS studio VU meters, `0 dB` hairline, pre-fader input indicators & hold ticks,
//! live bus phase correlation bars, `HOT`/`!CLIP` status badges, live top-down Compressor/Limiter
//! GR meters, glowing fader thumbs, pan bars, M/S pills, and a scrollable vertical selected-channel
//! detail stack aligned with the selected control.
use crate::chrome::{deck_frame_inner_rect_scaled, draw_deck_frame, DeckFrameSpec};
use crate::decks::output::METER_ZERO_DB_NORM;
use crate::display::{trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitShape, HitTarget, MixerHit};
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{draw_dashed_polyline, draw_glass_top_sheen, eval_cubic_bezier};
use crate::widgets::studio::{GrMeter, MeterOrientation, StereoMeter};
use cadence_app::view::{
    mixer_bank_scroll_window, mixer_detail_scroll_window, ListZoom, MixerCapacity, MixerDeckView,
    MixerRackView, MixerRole, MixerSlot, RackRef, UiModeKind, METER_SCALE_MARKS,
};

/// Minimum logical width of a single vertical mixer channel strip.
pub const MIXER_MIN_STRIP_W: f32 = 88.0;
/// Maximum logical width of a single vertical mixer channel strip so strips stay
/// consistent console widths regardless of channel count, scroll offset, or zoom.
pub const MIXER_MAX_STRIP_W: f32 = 112.0;

const STRIP_GAP: f32 = 4.0;
const MASTER_DIVIDER_W: f32 = 10.0;
const OVERFLOW_RAIL_W: f32 = 20.0;
const OVERFLOW_RAIL_NARROW_W: f32 = 16.0;
const OVERFLOW_RAIL_GAP: f32 = 4.0;

const STRIP_CHIP_H: f32 = 16.0;
const STRIP_CHIP_GAP: f32 = 2.0;
const STRIP_INSET_Y: f32 = 5.0;
const STRIP_HEADER_H: f32 = 35.0;
const STRIP_BOTTOM_H: f32 = 58.0;
const MIN_FADER_H: f32 = 56.0;
const CHIP_BAY_PAD: f32 = 2.0;
const MIN_CHIP_H: f32 = 14.0;
const MIN_CONTROL_W: f32 = 64.0;
const CONSOLE_TELEMETRY_H: f32 = 22.0;
const MIXER_MIN_W: f32 = 120.0;
const MIXER_MIN_H: f32 = 90.0;
const STRIP_MIN_INNER_H: f32 = 64.0;

pub(crate) fn mixer_capacity(
    width: f32,
    height: f32,
    zoom: ListZoom,
    strips: usize,
) -> cadence_app::view::MixerCapacity {
    MixerGeometry::new(Rect::new(0., 0., width, height), strips, true, zoom).capacity()
}

#[derive(Clone, Copy)]
struct ChipGeometry {
    height: f32,
    rows: usize,
}

impl ChipGeometry {
    fn new(inner_h: f32, strip_h: f32, zoom: ListZoom) -> Self {
        // Increase row pitch inside the chip budget, never by stealing fader travel.
        let available = (strip_h
            - 2.0 * STRIP_INSET_Y
            - STRIP_HEADER_H
            - STRIP_BOTTOM_H
            - MIN_FADER_H
            - CHIP_BAY_PAD)
            .max(0.0);
        let height = (STRIP_CHIP_H * zoom.vertical()).max(MIN_CHIP_H);
        let pitch = height + STRIP_CHIP_GAP;
        let baseline = mixer_detail_visible_rows(inner_h);
        let budget = baseline as f32 * (STRIP_CHIP_H + STRIP_CHIP_GAP);
        let requested = ((budget / pitch).round() as usize).max(usize::from(baseline != 0));
        let rows = requested.min((available / pitch).floor() as usize);
        Self { height, rows }
    }

    fn pitch(self) -> f32 {
        self.height + STRIP_CHIP_GAP
    }

    fn bay_height(self) -> f32 {
        if self.rows == 0 {
            0.0
        } else {
            self.rows as f32 * self.pitch() + CHIP_BAY_PAD
        }
    }
}

struct MixerGeometry {
    layout: MixerStripLayout,
    strips_area: Rect,
    routing_area: Rect,
    telemetry_area: Rect,
    chips: ChipGeometry,
}

impl MixerGeometry {
    fn fits(inner: Rect) -> bool {
        inner.w >= MIXER_MIN_W && inner.h >= MIXER_MIN_H
    }

    fn new(inner: Rect, channels: usize, has_master: bool, zoom: ListZoom) -> Self {
        let telemetry_h = if inner.h >= 120.0 {
            CONSOLE_TELEMETRY_H
        } else {
            0.0
        };
        let (console, telemetry_area) = inner.split_bottom(telemetry_h);
        let routing_h = if console.h >= 240.0 && channels >= 2 {
            30.0
        } else {
            0.0
        };
        let (mut strips_area, routing_area) = console.split_bottom(routing_h);
        strips_area.h = (strips_area.h - 4.0).max(0.0);
        let layout = compute_strip_layout(inner.x, inner.w, channels, has_master, zoom);
        let chips = ChipGeometry::new(inner.h, strips_area.h, zoom);
        Self {
            layout,
            strips_area,
            routing_area,
            telemetry_area,
            chips,
        }
    }

    fn capacity(&self) -> MixerCapacity {
        MixerCapacity::new(
            self.layout.bank_slots,
            self.chips.rows,
            self.layout.master_pinned,
        )
    }
}

fn overflow_rail_width(width: f32) -> f32 {
    if width < 360.0 {
        OVERFLOW_RAIL_NARROW_W
    } else {
        OVERFLOW_RAIL_W
    }
}

/// Fixed visible row count for the bottom channel detail stack from Mixer inner height.
pub fn mixer_detail_visible_rows(inner_h: f32) -> usize {
    if !inner_h.is_finite() || inner_h < 220.0 {
        0
    } else if inner_h < 300.0 {
        2
    } else if inner_h < 380.0 {
        3
    } else if inner_h < 460.0 {
        4
    } else if inner_h < 580.0 {
        5
    } else {
        6
    }
}

fn mixer_bank_capacity_for_width(
    area_w: f32,
    total_channels: usize,
    master_pinned: bool,
    min_strip_w: f32,
) -> usize {
    const MAX_CONSOLE_BANK_SLOTS: usize = 24;
    let bank_len = total_channels
        .saturating_sub(usize::from(master_pinned))
        .max(1);
    let reserved = if master_pinned {
        min_strip_w + MASTER_DIVIDER_W
    } else {
        0.0
    };
    let capacity = |width: f32| {
        (((width - reserved + STRIP_GAP) / (min_strip_w + STRIP_GAP)).floor() as usize)
            .clamp(1, MAX_CONSOLE_BANK_SLOTS.min(bank_len))
    };
    if capacity(area_w) == bank_len {
        return bank_len;
    }
    capacity(area_w - 2.0 * (overflow_rail_width(area_w) + OVERFLOW_RAIL_GAP))
}

/// Deterministic horizontal console strip geometry computed solely from viewport width
/// and total channel count (independent of scroll position so strips never shift or resize).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixerStripLayout {
    pub master_pinned: bool,
    pub bank_overflows: bool,
    pub bank_slots: usize,
    pub strip_w: f32,
    pub rail_w: f32,
    pub left_rail_x: f32,
    pub bank_x: f32,
    pub right_rail_x: f32,
    pub divider_x: f32,
    pub master_x: f32,
}

/// Scale the card width independently of fonts, meters and pointer handles.
fn compute_strip_layout(
    area_x: f32,
    area_w: f32,
    total_channels: usize,
    has_master: bool,
    zoom: ListZoom,
) -> MixerStripLayout {
    let min_strip_w = (MIXER_MIN_STRIP_W * zoom.horizontal()).max(MIN_CONTROL_W);
    let max_strip_w = MIXER_MAX_STRIP_W * zoom.horizontal();
    let safe_w = if area_w.is_finite() {
        area_w.max(0.0)
    } else {
        0.0
    };
    let can_pin_master = has_master
        && total_channels >= 2
        && safe_w >= 2.0 * min_strip_w + MASTER_DIVIDER_W
        && (total_channels == 2
            || safe_w
                >= 2.0 * (MIN_CONTROL_W + overflow_rail_width(safe_w) + OVERFLOW_RAIL_GAP)
                    + MASTER_DIVIDER_W);
    let bank_slots =
        mixer_bank_capacity_for_width(safe_w, total_channels, can_pin_master, min_strip_w);

    if can_pin_master {
        let bank_len = total_channels - 1;
        let bank_overflows = bank_slots < bank_len;

        if !bank_overflows {
            let unscrolled_w = (safe_w - MASTER_DIVIDER_W).max(0.0);
            let gaps = bank_len.saturating_sub(1) as f32 * STRIP_GAP;
            let fit_w = (unscrolled_w - gaps) / total_channels as f32;
            let strip_w = fit_w.clamp(min_strip_w, max_strip_w);
            let master_x = area_x + safe_w - strip_w;
            let divider_x = master_x - MASTER_DIVIDER_W;
            return MixerStripLayout {
                master_pinned: true,
                bank_overflows: false,
                bank_slots,
                strip_w,
                rail_w: 0.0,
                left_rail_x: area_x,
                bank_x: area_x,
                right_rail_x: divider_x,
                divider_x,
                master_x,
            };
        }

        let rail_w = overflow_rail_width(safe_w);
        let chrome_w = 2.0 * (rail_w + OVERFLOW_RAIL_GAP) + MASTER_DIVIDER_W;
        let avail = (safe_w - chrome_w).max(min_strip_w);
        let gaps = bank_slots.saturating_sub(1) as f32 * STRIP_GAP;
        let fit_w = (avail - gaps) / (bank_slots + 1) as f32;
        let strip_w = fit_w.clamp(MIN_CONTROL_W, max_strip_w);
        let left_rail_x = area_x;
        let bank_x = left_rail_x + rail_w + OVERFLOW_RAIL_GAP;
        let master_x = area_x + safe_w - strip_w;
        let divider_x = master_x - MASTER_DIVIDER_W;
        let right_rail_x = divider_x - rail_w;
        return MixerStripLayout {
            master_pinned: true,
            bank_overflows: true,
            bank_slots,
            strip_w,
            rail_w,
            left_rail_x,
            bank_x,
            right_rail_x,
            divider_x,
            master_x,
        };
    }

    // Unpinned mode: either no Master strip in view, only 1 total channel, or ultra-narrow pane.
    let bank_len = total_channels.max(1);
    let bank_overflows = bank_slots < bank_len;
    if !bank_overflows {
        let gaps = bank_len.saturating_sub(1) as f32 * STRIP_GAP;
        let fit_w = (safe_w - gaps) / bank_len as f32;
        let strip_w = fit_w.clamp(MIN_CONTROL_W, max_strip_w).min(safe_w);
        return MixerStripLayout {
            master_pinned: false,
            bank_overflows: false,
            bank_slots,
            strip_w,
            rail_w: 0.0,
            left_rail_x: area_x,
            bank_x: area_x,
            right_rail_x: area_x + safe_w,
            divider_x: area_x + safe_w,
            master_x: area_x + safe_w,
        };
    }

    let rail_w = overflow_rail_width(safe_w);
    let chrome_w = 2.0 * (rail_w + OVERFLOW_RAIL_GAP);
    let avail = (safe_w - chrome_w).max(MIN_CONTROL_W);
    let gaps = bank_slots.saturating_sub(1) as f32 * STRIP_GAP;
    let fit_w = (avail - gaps) / bank_slots as f32;
    let strip_w = fit_w.clamp(MIN_CONTROL_W, max_strip_w).min(avail);
    let left_rail_x = area_x;
    let bank_x = left_rail_x + rail_w + OVERFLOW_RAIL_GAP;
    let right_rail_x = area_x + safe_w - rail_w;
    MixerStripLayout {
        master_pinned: false,
        bank_overflows: true,
        bank_slots,
        strip_w,
        rail_w,
        left_rail_x,
        bank_x,
        right_rail_x,
        divider_x: right_rail_x,
        master_x: area_x + safe_w,
    }
}

struct DetailRow {
    slot: MixerSlot,
    tag: String,
    title: String,
    value: String,
    bar: Option<f32>,
    controlled: bool,
    accent: Color,
    dimmed: bool,
}

fn build_detail_rows(ch: &MixerRackView, theme: &Theme) -> Vec<DetailRow> {
    let mut rows = Vec::with_capacity(ch.chain.len() + ch.sends.len() + ch.ducks.len() + 1);
    for (i, (fx_name, bypassed)) in ch.chain.iter().enumerate() {
        rows.push(DetailRow {
            slot: MixerSlot::Insert(i),
            tag: format!("FX {}", i + 1),
            title: fx_name.clone(),
            value: if *bypassed {
                "BYPASSED".into()
            } else {
                "ACTIVE".into()
            },
            bar: None,
            controlled: false,
            accent: if *bypassed {
                theme.text.muted
            } else {
                theme.accent.modulation
            },
            dimmed: *bypassed,
        });
    }
    for (i, (send_name, amt)) in ch.sends.iter().enumerate() {
        let controlled = ch.send_controlled.get(i).copied().unwrap_or(false);
        rows.push(DetailRow {
            slot: MixerSlot::Send(i),
            tag: "SND".into(),
            title: format!("→ {send_name}"),
            value: format!("{:.0}%", amt * 100.0),
            bar: Some(amt.clamp(0.0, 1.0)),
            controlled,
            accent: if controlled {
                theme.accent.modulation
            } else {
                theme.accent.warning_key
            },
            dimmed: false,
        });
    }
    if !matches!(ch.role, MixerRole::Master | MixerRole::Return) {
        rows.push(DetailRow {
            slot: MixerSlot::Output,
            tag: "OUT".into(),
            title: format!("Output bus → {}", ch.route_name),
            value: ch.route_name.clone(),
            bar: None,
            controlled: false,
            accent: theme.accent.routing,
            dimmed: false,
        });
    }
    for (i, duck_name) in ch.ducks.iter().enumerate() {
        let (title, value, bar) = match ch.duck_details.get(i) {
            Some((depth, recovery_ms, src)) => (
                format!("{duck_name} ← {src}"),
                format!("{:.0}% · {:.0}ms", depth * 100.0, recovery_ms),
                Some(depth.clamp(0.0, 1.0)),
            ),
            None => (duck_name.clone(), "DUCK".into(), None),
        };
        rows.push(DetailRow {
            slot: MixerSlot::Duck(i),
            tag: "DUCK".into(),
            title,
            value,
            bar,
            controlled: false,
            accent: theme.accent.alert,
            dimmed: false,
        });
    }
    rows
}

fn draw_overflow_rail(
    dl: &mut DisplayList,
    rect: Rect,
    arrow: &str,
    hidden_count: usize,
    theme: &Theme,
) {
    let active = hidden_count > 0;
    let (fill, border, arrow_col) = if active {
        let (bg, bdr, fg) = theme.pill_colors(theme.accent.focus, false);
        (bg, bdr, fg)
    } else {
        (
            theme.dimmed(theme.surface.recessed, theme.opacity.secondary),
            theme.dimmed(theme.border.subtle, theme.opacity.muted),
            theme.dimmed(theme.text.muted, theme.opacity.faint),
        )
    };
    dl.panel(
        rect,
        fill,
        border,
        theme.radii.badge,
        theme.stroke.hairline,
        if active {
            theme.glow.subtle
        } else {
            theme.glow.none
        },
    );
    let cy = rect.y + rect.h * 0.5;
    let arrow_y = if active && rect.h >= 54.0 {
        cy - 15.0
    } else {
        cy - 8.0
    };
    dl.text(
        Rect::new(rect.x, arrow_y, rect.w, 16.0),
        arrow,
        theme.font.body,
        true,
        arrow_col,
        TextAlign::Center,
    );
    if active && rect.h >= 54.0 {
        dl.text(
            Rect::new(rect.x, cy + 2.0, rect.w, 14.0),
            format!("{hidden_count}"),
            theme.font.micro,
            true,
            arrow_col,
            TextAlign::Center,
        );
    }
}

fn draw_master_divider(
    dl: &mut DisplayList,
    divider_x: f32,
    y: f32,
    h: f32,
    master_selected: bool,
    theme: &Theme,
) {
    let line_col = if master_selected {
        theme.subtle_border(theme.accent.focus)
    } else {
        theme.border.hairline
    };
    dl.rounded(
        Rect::new(
            divider_x + (MASTER_DIVIDER_W - 2.0) * 0.5,
            y + 4.0,
            2.0,
            (h - 8.0).max(0.0),
        ),
        line_col,
        1.0,
    );
}

fn resolve_bank_window(view: &MixerDeckView, layout: &MixerStripLayout) -> (usize, usize, usize) {
    let bank_len = if layout.master_pinned {
        view.racks.len().saturating_sub(1)
    } else {
        view.racks.len()
    };
    let selected_bank_idx = if !view.bank_follow_selection
        || (layout.master_pinned && view.selected_index >= bank_len)
        || bank_len == 0
    {
        None
    } else {
        Some(view.selected_index.min(bank_len - 1))
    };
    let first = mixer_bank_scroll_window(
        selected_bank_idx,
        bank_len,
        layout.bank_slots,
        view.bank_scroll,
    );
    let shown = bank_len.saturating_sub(first).min(layout.bank_slots);
    (bank_len, first, shown)
}

pub fn draw_mixer(
    dl: &mut DisplayList,
    area: Rect,
    view: &MixerDeckView,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    let scale = theme.ui_scale();
    let inner_bounds = deck_frame_inner_rect_scaled(area, scale);
    let design_inner = if scale == 1.0 {
        inner_bounds
    } else {
        inner_bounds.scale(scale.recip())
    };
    let has_master = view
        .racks
        .last()
        .is_some_and(|c| c.role == MixerRole::Master);
    let geom = MixerGeometry::new(design_inner, view.racks.len(), has_master, view.zoom);
    let (bank_len, first, shown_bank) = resolve_bank_window(view, &geom.layout);
    let badge = if geom.layout.bank_overflows && shown_bank > 0 {
        if geom.layout.master_pinned {
            format!("{}-{} / {} + MST", first + 1, first + shown_bank, bank_len)
        } else {
            format!("{}-{} / {}", first + 1, first + shown_bank, bank_len)
        }
    } else {
        format!("{} racks", view.racks.len())
    };
    let inner = draw_deck_frame(
        dl,
        area,
        &DeckFrameSpec {
            title: "MIXER",
            right_badge: Some(&badge),
            accent: theme.accent.focus,
            focused,
            mode,
        },
        theme,
    );
    debug_assert_eq!(inner, inner_bounds);
    dl.with_lens_geometry(inner, theme, |dl, inner, theme| {
        if !MixerGeometry::fits(inner) {
            return;
        }
        let selected_ch = view.racks.get(view.selected_index);
        let MixerGeometry {
            layout,
            strips_area,
            routing_area,
            telemetry_area,
            chips,
        } = geom;
        let strip_h = strips_area.h;
        let left_hidden = first;
        let right_hidden = bank_len.saturating_sub(first + shown_bank);
        let mut visible_pins: Vec<(RackRef, f32, MixerRole, bool)> =
            Vec::with_capacity(shown_bank + usize::from(layout.master_pinned));

        if layout.bank_overflows {
            draw_overflow_rail(
                dl,
                Rect::new(layout.left_rail_x, strips_area.y, layout.rail_w, strip_h),
                "<",
                left_hidden,
                theme,
            );
        }

        for (slot, ch) in view.racks[..bank_len]
            .iter()
            .skip(first)
            .take(shown_bank)
            .enumerate()
        {
            let x = layout.bank_x + slot as f32 * (layout.strip_w + STRIP_GAP);
            let rect = Rect::new(x, strips_area.y, layout.strip_w, strip_h);
            visible_pins.push((ch.rack, rect.center()[0], ch.role, ch.selected));
            draw_strip(dl, rect, ch, view, focused, chips, theme);
        }

        if layout.bank_overflows {
            draw_overflow_rail(
                dl,
                Rect::new(layout.right_rail_x, strips_area.y, layout.rail_w, strip_h),
                ">",
                right_hidden,
                theme,
            );
        }

        if layout.master_pinned {
            if let Some(master) = view.racks.last() {
                draw_master_divider(
                    dl,
                    layout.divider_x,
                    strips_area.y,
                    strip_h,
                    master.selected,
                    theme,
                );
                let mrect = Rect::new(layout.master_x, strips_area.y, layout.strip_w, strip_h);
                visible_pins.push((master.rack, mrect.center()[0], master.role, master.selected));
                draw_strip(dl, mrect, master, view, focused, chips, theme);
            }
        }

        if routing_area.h > 0.0 {
            let off_left_x = if layout.bank_overflows {
                layout.left_rail_x + layout.rail_w * 0.5
            } else {
                routing_area.x + 8.0
            };
            let off_right_x = if layout.bank_overflows {
                layout.right_rail_x + layout.rail_w * 0.5
            } else {
                routing_area.right() - 8.0
            };
            draw_routing_gutter(
                dl,
                routing_area,
                view,
                &visible_pins,
                first,
                (off_left_x, off_right_x),
                theme,
            );
        }

        // Single-line bottom console telemetry bar for the selected channel.
        if let Some(ch) = selected_ch {
            if telemetry_area.h >= 16.0 {
                draw_console_telemetry_bar(
                    dl,
                    telemetry_area,
                    ch,
                    view.focused_slot,
                    view.detail_follow_selection,
                    view.detail_scroll,
                    chips.rows,
                    theme,
                );
            }
        }
    });
}

#[derive(Clone, Copy)]
enum RoutingLinkKind {
    Bus,
    Send { amount: f32, controlled: bool },
    Duck,
}

#[derive(Clone, Copy)]
struct RoutingLink {
    src: RackRef,
    dst: RackRef,
    kind: RoutingLinkKind,
}

#[derive(Clone, Copy)]
enum PinLoc {
    Visible(f32),
    OffLeft,
    OffRight,
}

fn draw_routing_gutter(
    dl: &mut DisplayList,
    area: Rect,
    view: &MixerDeckView,
    visible_pins: &[(RackRef, f32, MixerRole, bool)],
    first: usize,
    (off_left_x, off_right_x): (f32, f32),
    theme: &Theme,
) {
    if area.h < 18.0 || visible_pins.is_empty() {
        return;
    }
    dl.with_clip(area, |dl| {
        dl.fill(area, theme.surface.recessed);
        dl.fill(
            Rect::new(area.x, area.y, area.w, 1.0),
            theme.border.hairline,
        );

        let pin_y = area.y + 4.5;
        let focus_ch = view.racks.get(view.selected_index).map(|c| c.rack);
        let hover_ch = view.hovered_rack.filter(|&hc| Some(hc) != focus_ch);

        let resolve_loc = |target: RackRef| -> Option<PinLoc> {
            if let Some(&(_, x, _, _)) = visible_pins.iter().find(|(ch, _, _, _)| *ch == target) {
                return Some(PinLoc::Visible(x));
            }
            let idx = view.racks.iter().position(|c| c.rack == target)?;
            if idx < first {
                Some(PinLoc::OffLeft)
            } else {
                Some(PinLoc::OffRight)
            }
        };

        let mut links: Vec<RoutingLink> = Vec::new();
        for ch in &view.racks {
            if let Some(dst) = ch.output_target {
                if dst != ch.rack {
                    links.push(RoutingLink {
                        src: ch.rack,
                        dst,
                        kind: RoutingLinkKind::Bus,
                    });
                }
            }
            for (i, &(dst, amount)) in ch.send_targets.iter().enumerate() {
                if amount > 0.005 && dst != ch.rack {
                    let controlled = ch.send_controlled.get(i).copied().unwrap_or(false);
                    links.push(RoutingLink {
                        src: ch.rack,
                        dst,
                        kind: RoutingLinkKind::Send { amount, controlled },
                    });
                }
            }
            for &src in &ch.duck_sources {
                if src != ch.rack {
                    links.push(RoutingLink {
                        src,
                        dst: ch.rack,
                        kind: RoutingLinkKind::Duck,
                    });
                }
            }
        }

        let mut drawn_send_pills: Vec<Rect> = Vec::new();
        let mut draw_cable = |dl: &mut DisplayList,
                              link: RoutingLink,
                              lane_idx: usize,
                              highlighted: bool| {
            let (Some(src_loc), Some(dst_loc)) = (resolve_loc(link.src), resolve_loc(link.dst))
            else {
                return;
            };
            let (x0, x1) = match (src_loc, dst_loc) {
                (PinLoc::OffLeft, PinLoc::OffLeft) | (PinLoc::OffRight, PinLoc::OffRight) => return,
                (PinLoc::Visible(a), PinLoc::Visible(b)) => (a, b),
                (PinLoc::Visible(a), PinLoc::OffLeft) => (a, off_left_x),
                (PinLoc::Visible(a), PinLoc::OffRight) => (a, off_right_x),
                (PinLoc::OffLeft, PinLoc::Visible(b)) => (off_left_x, b),
                (PinLoc::OffRight, PinLoc::Visible(b)) => (off_right_x, b),
                (PinLoc::OffLeft, PinLoc::OffRight) => (off_left_x, off_right_x),
                (PinLoc::OffRight, PinLoc::OffLeft) => (off_right_x, off_left_x),
            };
            if (x1 - x0).abs() < 2.0 {
                return;
            }
            let base_col = match link.kind {
                RoutingLinkKind::Bus => theme.accent.routing,
                RoutingLinkKind::Send { controlled, .. } => {
                    if controlled {
                        theme.accent.modulation
                    } else {
                        theme.accent.warning_key
                    }
                }
                RoutingLinkKind::Duck => theme.accent.alert,
            };
            let alpha = if highlighted { 0.92 } else { 0.38 };
            let width = if highlighted { 1.8 } else { 1.25 };
            let emissive = if highlighted { 0.22 } else { 0.0 };
            let col = theme.dimmed(base_col, alpha);

            let lane_slot = match link.kind {
                RoutingLinkKind::Bus => (lane_idx % 3) as f32,
                RoutingLinkKind::Send { .. } => 1.5 + (lane_idx % 2) as f32,
                RoutingLinkKind::Duck => 2.4,
            };
            let max_depth = (area.bottom() - pin_y - 3.0).max(8.0);
            let ctrl_y = (pin_y + 10.0 + lane_slot * ((max_depth - 6.0).max(4.0) / 2.6))
                .min(area.bottom() - 2.0);
            let y_start = if matches!(src_loc, PinLoc::Visible(_)) {
                pin_y
            } else {
                (pin_y + max_depth * 0.55).min(area.bottom() - 4.0)
            };
            let y_end = if matches!(dst_loc, PinLoc::Visible(_)) {
                pin_y
            } else {
                (pin_y + max_depth * 0.55).min(area.bottom() - 4.0)
            };
            let p0 = [x0, y_start];
            let c1 = [x0, ctrl_y];
            let c2 = [x1, ctrl_y];
            let p3 = [x1, y_end];

            let mut pts_arr = Vec::with_capacity(17);
            let mut pts_xy = Vec::with_capacity(17);
            for s in 0..=16 {
                let t = s as f32 / 16.0;
                let p = eval_cubic_bezier(p0, c1, c2, p3, t);
                let py = p[1].min(area.bottom() - 2.0);
                pts_arr.push([p[0], py]);
                pts_xy.push((p[0], py));
            }

            match link.kind {
                RoutingLinkKind::Bus => {
                    dl.polyline(&pts_xy, width, col, emissive, None);
                }
                RoutingLinkKind::Send { amount, .. } => {
                    draw_dashed_polyline(dl, &pts_arr, width, col, 5.0, 3.0, emissive);
                    if highlighted && (x1 - x0).abs() >= 48.0 {
                        let lbl = format!("{:.0}%", amount * 100.0);
                        let pfont = theme.font.nano;
                        let pw = (lbl.len() as f32 * theme.char_width(pfont) + 8.0).max(24.0);
                        let ph = 12.0;
                        let candidate_ts = [0.50_f32, 0.36, 0.64, 0.26, 0.74];
                        let chosen = candidate_ts.iter().find_map(|&t| {
                            let pt = eval_cubic_bezier(p0, c1, c2, p3, t);
                            let pr = Rect::new(
                                (pt[0] - pw * 0.5).clamp(
                                    area.x + 2.0,
                                    (area.right() - pw - 2.0).max(area.x + 2.0),
                                ),
                                (pt[1] - ph * 0.5).clamp(
                                    area.y + 4.0,
                                    (area.bottom() - ph - 1.0).max(area.y + 4.0),
                                ),
                                pw,
                                ph,
                            );
                            let padded = pr.expand(2.0);
                            (!drawn_send_pills
                                .iter()
                                .any(|other| !other.intersect(padded).is_empty()))
                            .then_some(pr)
                        });
                        if let Some(pr) = chosen {
                            let (pbg, pbdr, pfg) = theme.pill_colors(base_col, false);
                            dl.panel(pr, pbg, pbdr, theme.radii.badge, 0.8, theme.glow.none);
                            dl.text(pr, lbl, pfont, true, pfg, TextAlign::Center);
                            drawn_send_pills.push(pr);
                        }
                    }
                }
                RoutingLinkKind::Duck => {
                    draw_dashed_polyline(dl, &pts_arr, width, col, 3.0, 3.0, emissive);
                }
            }

            // Directional edge indicator when a focused link connects to a scrolled-off strip.
            if highlighted {
                let arrow_font = theme.font.micro;
                if matches!(src_loc, PinLoc::OffLeft) || matches!(dst_loc, PinLoc::OffLeft) {
                    dl.text(
                        Rect::new(off_left_x - 6.0, area.y + area.h * 0.35, 12.0, 12.0),
                        "←",
                        arrow_font,
                        true,
                        col,
                        TextAlign::Center,
                    );
                }
                if matches!(src_loc, PinLoc::OffRight) || matches!(dst_loc, PinLoc::OffRight) {
                    dl.text(
                        Rect::new(off_right_x - 6.0, area.y + area.h * 0.35, 12.0, 12.0),
                        "→",
                        arrow_font,
                        true,
                        col,
                        TextAlign::Center,
                    );
                }
            }
        };

        // FL-style routing gutter: keep quiet jack sockets on every strip, and draw cables
        // exclusively for the hovered strip (subtle ghost preview) and selected strip (full highlight).
        if let Some(hc) = hover_ch {
            for (i, &link) in links.iter().enumerate() {
                if (link.src == hc || link.dst == hc)
                    && !focus_ch.is_some_and(|fc| link.src == fc || link.dst == fc)
                {
                    draw_cable(dl, link, i, false);
                }
            }
        }
        for (i, &link) in links.iter().enumerate() {
            let highlighted = focus_ch.is_some_and(|fc| link.src == fc || link.dst == fc);
            if highlighted {
                draw_cable(dl, link, i, true);
            }
        }

        // Pin socket terminals along top gutter edge for each visible strip.
        for &(ch, cx, role, selected) in visible_pins {
            let is_bus_input =
                matches!(role, MixerRole::Bus | MixerRole::Return | MixerRole::Master);
            let connected_to_focus = focus_ch.is_some_and(|fc| {
                links
                    .iter()
                    .any(|l| (l.src == fc && l.dst == ch) || (l.dst == fc && l.src == ch))
            });
            let r = if is_bus_input { 3.5 } else { 2.5 };
            let pin_col = if selected {
                theme.accent.focus
            } else if connected_to_focus {
                theme.accent.routing
            } else if is_bus_input {
                theme.dimmed(theme.accent.routing, theme.opacity.prominent)
            } else {
                theme.text.muted
            };
            let dot = Rect::new(cx - r, pin_y - r, r * 2.0, r * 2.0);
            if is_bus_input {
                dl.panel(
                    dot,
                    theme.surface.elevated,
                    pin_col,
                    r,
                    theme.stroke.focus,
                    if selected {
                        theme.glow.active
                    } else {
                        theme.glow.none
                    },
                );
            } else {
                dl.rounded(dot, pin_col, r);
            }
            let hit_rect = Rect::new(cx - 10.0, area.y, 20.0, 12.0);
            let hit = if matches!(role, MixerRole::Voice | MixerRole::Bus) {
                HitTarget::Mixer(MixerHit::DetailRow {
                    rack: ch,
                    slot: MixerSlot::Output,
                })
            } else {
                HitTarget::Mixer(MixerHit::Strip(ch))
            };
            dl.push_hit_rect(hit_rect, hit);
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn draw_console_telemetry_bar(
    dl: &mut DisplayList,
    area: Rect,
    ch: &MixerRackView,
    focused_slot: MixerSlot,
    detail_follow_selection: bool,
    prev_detail_scroll: usize,
    visible_rows: usize,
    theme: &Theme,
) {
    dl.fill(
        Rect::new(area.x, area.y, area.w, 1.0),
        theme.border.hairline,
    );

    let rows = build_detail_rows(ch, theme);
    let focused_idx = detail_follow_selection
        .then(|| rows.iter().position(|r| r.slot == focused_slot))
        .flatten();
    let scroll = if visible_rows > 0 {
        mixer_detail_scroll_window(focused_idx, rows.len(), visible_rows, prev_detail_scroll)
    } else {
        0
    };
    let scroll_badge = (visible_rows > 0 && rows.len() > visible_rows).then(|| {
        let start = scroll + 1;
        let end = (scroll + visible_rows).min(rows.len());
        let arrow = match (scroll > 0, end < rows.len()) {
            (true, true) => "↕",
            (true, false) => "↑",
            (false, true) => "↓",
            (false, false) => "",
        };
        format!("{arrow}{start}-{end}/{}", rows.len())
    });

    let meter_str = ch
        .meter_detail_summary
        .as_deref()
        .unwrap_or("awaiting engine");
    let live_gain_str = match (&ch.effective_gain_db, ch.automated_gain_scale) {
        (Some(eff_db), Some(scale)) => {
            format!(" · live {eff_db} dB ({:.0}%)", scale * 100.0)
        }
        (Some(eff_db), None) => format!(" · live {eff_db} dB"),
        _ => String::new(),
    };
    let live_pan_str = match &ch.effective_pan_label {
        Some(eff_pan) => format!(" (live {eff_pan})"),
        None => String::new(),
    };

    let cw = theme.char_width(theme.font.caption);
    let scroll_badge_w = scroll_badge
        .as_ref()
        .map_or(0.0, |s| s.chars().count() as f32 * cw + 12.0);
    let scroll_badge_gap = if scroll_badge.is_some() { 6.0 } else { 0.0 };
    let hdr_w = (area.w - scroll_badge_w - scroll_badge_gap - 6.0).max(40.0);
    let max_h_chars = (hdr_w / theme.char_width(theme.font.small)).max(12.0) as usize;
    let readout = format!(
        "{} dB{live_gain_str} · pan {}{live_pan_str} · {meter_str}",
        ch.gain_db, ch.pan_label
    );
    let header_line =
        if ch.name.chars().count() + " · trim ".chars().count() + readout.chars().count()
            <= max_h_chars
        {
            format!("{} · trim {readout}", ch.name)
        } else {
            let max_name = max_h_chars
                .saturating_sub(readout.chars().count() + 3)
                .max(5);
            format!("{} · {readout}", trim_label(&ch.name, max_name))
        };
    dl.text(
        Rect::new(area.x + 2.0, area.y + 3.0, hdr_w, 18.0),
        trim_label(&header_line, max_h_chars),
        theme.font.small,
        true,
        theme.text.primary,
        TextAlign::Left,
    );
    if let Some(ref sb_text) = scroll_badge {
        let sc_rect = Rect::new(
            area.right() - scroll_badge_w,
            area.y + 3.0,
            scroll_badge_w,
            17.0,
        );
        dl.panel(
            sc_rect,
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.none,
        );
        dl.text(
            sc_rect.inset(4.0, 0.0),
            sb_text,
            theme.font.caption,
            true,
            theme.text.secondary,
            TextAlign::Center,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_strip_chip_bay(
    dl: &mut DisplayList,
    bay: Rect,
    ch: &MixerRackView,
    rows: &[DetailRow],
    focused_slot: Option<MixerSlot>,
    chip_follow: bool,
    prev_detail_scroll: usize,
    chips: ChipGeometry,
    deck_focused: bool,
    theme: &Theme,
) {
    let visible_rows = chips.rows;
    if bay.is_empty() || visible_rows == 0 || rows.is_empty() {
        return;
    }
    let focused_idx = chip_follow
        .then(|| focused_slot.and_then(|fs| rows.iter().position(|r| r.slot == fs)))
        .flatten();
    let scroll =
        mixer_detail_scroll_window(focused_idx, rows.len(), visible_rows, prev_detail_scroll);
    let slot_accent = theme.accent.focus;
    let font = theme.font.micro;
    let cw = theme.char_width(font);

    dl.with_clip(bay, |dl| {
        for (vis_idx, row) in rows.iter().skip(scroll).take(visible_rows).enumerate() {
            let cy = bay.y + vis_idx as f32 * chips.pitch();
            if cy + chips.height > bay.bottom() + 0.5 {
                break;
            }
            let cr = Rect::new(bay.x, cy, bay.w, chips.height);
            let is_active = deck_focused && focused_slot == Some(row.slot);
            let chip_accent = if is_active { slot_accent } else { row.accent };
            let (bg, border, _) = if is_active {
                theme.pill_colors(chip_accent, false)
            } else {
                (
                    theme.surface.recessed,
                    theme.border.hairline,
                    theme.text.secondary,
                )
            };
            dl.panel(
                cr,
                bg,
                border,
                theme.radii.badge,
                if is_active {
                    theme.stroke.focus
                } else {
                    theme.stroke.hairline
                },
                if is_active {
                    theme.glow.active
                } else {
                    theme.glow.none
                },
            );

            // Left semantic accent pip.
            dl.rounded(
                Rect::new(cr.x + 2.0, cr.y + 3.0, 2.0, (cr.h - 6.0).max(4.0)),
                if is_active {
                    chip_accent
                } else {
                    theme.dimmed(
                        row.accent,
                        if row.dimmed {
                            theme.opacity.ghost
                        } else {
                            theme.opacity.strong
                        },
                    )
                },
                1.0,
            );

            // Mini bottom gauge for Sends / Ducks.
            if let Some(norm) = row.bar {
                let track = Rect::new(cr.x + 5.0, cr.bottom() - 3.0, (cr.w - 10.0).max(8.0), 2.0);
                dl.rounded(track, theme.meter.track_bg, 1.0);
                let fw = (track.w * norm.clamp(0.0, 1.0)).max(0.0);
                if fw > 0.5 {
                    dl.rounded(Rect::new(track.x, track.y, fw, track.h), chip_accent, 1.0);
                }
            }

            let chip_label = match row.slot {
                MixerSlot::Insert(_) => {
                    if row.dimmed {
                        format!("{} ({})", row.tag, row.title)
                    } else {
                        format!("{} {}", row.tag, row.title)
                    }
                }
                MixerSlot::Send(_) => format!("{} {}", row.tag, row.value),
                MixerSlot::Output => format!("→ {}", row.value),
                MixerSlot::Duck(_) => format!("DUCK {}", row.value),
                MixerSlot::Fader | MixerSlot::Pan => row.title.clone(),
            };
            let text_rect = Rect::new(
                cr.x + 6.0,
                cr.y,
                (cr.w - 10.0).max(8.0),
                if row.bar.is_some() { cr.h - 2.0 } else { cr.h },
            );
            let max_c = (text_rect.w / cw).floor().max(3.0) as usize;
            let text_col = if is_active {
                theme.text.primary
            } else if row.dimmed {
                theme.text.muted
            } else if row.controlled {
                theme.accent.modulation
            } else {
                theme.text.secondary
            };
            dl.text(
                text_rect,
                trim_label(&chip_label, max_c),
                font,
                is_active || row.controlled,
                text_col,
                TextAlign::Left,
            );

            dl.push_hit_rect(
                cr,
                HitTarget::Mixer(MixerHit::DetailRow {
                    rack: ch.rack,
                    slot: row.slot,
                }),
            );
        }

        // Explicit `+N` overflow indicator whenever strip chips exceed the visible row window.
        let hidden_above = scroll;
        let hidden_below = rows.len().saturating_sub(scroll + visible_rows);
        if hidden_above > 0 || hidden_below > 0 {
            let ov_lbl = match (hidden_above, hidden_below) {
                (0, b) => format!("+{b} ↓"),
                (a, 0) => format!("↑ +{a}"),
                (a, b) => format!("↑{a} +{b}"),
            };
            let ov_font = theme.font.nano;
            let ov_w = (ov_lbl.chars().count() as f32 * theme.char_width(ov_font) + 8.0)
                .clamp(24.0, (bay.w - 4.0).max(24.0));
            let ov_h = 12.0;
            let ov_r = Rect::new(
                bay.right() - ov_w - 1.0,
                bay.bottom() - ov_h - 1.0,
                ov_w,
                ov_h,
            );
            let (obg, obdr, ofg) = theme.pill_colors(theme.accent.focus, false);
            dl.panel(ov_r, obg, obdr, theme.radii.badge, 0.8, theme.glow.none);
            dl.text(ov_r, ov_lbl, ov_font, true, ofg, TextAlign::Center);
        }

        if ch.selected
            && ch.chain.is_empty()
            && ch.sends.is_empty()
            && ch.ducks.is_empty()
            && rows.len() < visible_rows
        {
            let hy = bay.y + rows.len() as f32 * chips.pitch();
            if hy + chips.height <= bay.bottom() + 0.5 {
                let hr = Rect::new(bay.x, hy, bay.w, chips.height);
                let hint = match ch.role {
                    MixerRole::Voice | MixerRole::Bus => "+ fx · snd",
                    MixerRole::Return | MixerRole::Master => "+ fx · duck",
                };
                dl.text(
                    hr,
                    hint,
                    font,
                    false,
                    theme.dimmed(theme.text.muted, theme.opacity.prominent),
                    TextAlign::Center,
                );
            }
        }
    });
}

fn role_color(role: MixerRole, theme: &Theme) -> Color {
    match role {
        MixerRole::Master => theme.accent.focus,
        MixerRole::Voice => theme.accent.routing,
        MixerRole::Bus => theme.accent.modulation,
        MixerRole::Return => theme.accent.warning_key,
    }
}

/// Paint and register a strip control together. Its calibrated drag area
/// stays independent of the single frame shared by focus and hover.
fn strip_control(
    dl: &mut DisplayList,
    target: MixerHit,
    hit: Rect,
    face: Rect,
    focused: bool,
    theme: &Theme,
) {
    if focused {
        let accent = theme.accent.focus;
        dl.panel(
            face,
            theme.translucent_tint(accent, theme.opacity.ghost),
            theme.focus_ring(accent),
            theme.radii.badge,
            theme.stroke.focus,
            theme.glow.active,
        );
    }
    dl.push_hit(
        HitShape::Control {
            hit,
            face,
            framed: focused,
        },
        HitTarget::Mixer(target),
    );
}

/// Single source of truth for vertical meter, fader, and dynamics GR column geometry inside a strip.
#[derive(Clone, Copy, Debug)]
struct StripMetersGeometry {
    show_scale: bool,
    scale_x: f32,
    scale_w: f32,
    meter_rect: Rect,
    show_corr: bool,
    fader_x: f32,
    fader_w: f32,
    cal_top: f32,
    cal_h: f32,
    cal_bottom: f32,
    y_zero: f32,
    headroom_h: f32,
    fader_hit: Rect,
    fader_face: Rect,
    fader_track: Rect,
    gr_rect: Option<Rect>,
}

impl StripMetersGeometry {
    fn measure(meters_region: Rect, role: MixerRole, has_gr: bool) -> Option<Self> {
        if meters_region.h < 20.0 {
            return None;
        }
        let v_inset = if meters_region.h >= 36.0 { 4.0 } else { 2.0 };
        let mf = meters_region.inset(3.0, v_inset);
        let stereo_meter_w = 22.0;
        let meter_to_fader = 9.0;
        let fader_w = 10.0;
        let gr_gap = 7.0;
        let gr_col_w = 6.0;
        let show_gr_bar = has_gr && mf.w >= 54.0;

        let core_w = stereo_meter_w
            + meter_to_fader
            + fader_w
            + if show_gr_bar { gr_gap + gr_col_w } else { 0.0 };
        let show_scale = mf.w >= core_w + 26.0 && mf.h >= 90.0;
        let scale_w = if show_scale { 22.0 } else { 0.0 };
        let scale_gap = if show_scale { 3.0 } else { 0.0 };
        let total_w = scale_w + scale_gap + core_w;
        let scale_x = mf.x + ((mf.w - total_w) * 0.5).max(0.0);

        let meter_x = scale_x + scale_w + scale_gap;
        let fader_x = meter_x + stereo_meter_w + meter_to_fader;
        let gr_x = fader_x + fader_w + gr_gap;

        let show_corr =
            matches!(role, MixerRole::Master | MixerRole::Bus | MixerRole::Return) && mf.h >= 76.0;
        // Align dB scale, StereoMeter inner bars, Fader track, and GrMeter onto one exact vertical span.
        let meter_span_h = if show_corr {
            (mf.h - 8.0).max(20.0)
        } else {
            mf.h
        };
        let cal_top = mf.y + 1.0;
        let cal_h = (meter_span_h - 2.0).max(16.0);
        let cal_bottom = cal_top + cal_h;
        let y_zero = cal_bottom - cal_h * METER_ZERO_DB_NORM;
        let headroom_h = (y_zero - cal_top).max(0.0);

        let fader_hit_left = (meter_x + stereo_meter_w).max(mf.x);
        let fader_hit_right = if show_gr_bar {
            (gr_x - 1.0).max(fader_x + fader_w + 6.0)
        } else {
            mf.right().max(fader_x + fader_w + 8.0)
        };
        let fader_hit = Rect::new(
            fader_hit_left,
            cal_top,
            (fader_hit_right - fader_hit_left).max(fader_w + 8.0),
            cal_h,
        );
        let fader_face = Rect::new(fader_x - 4.0, mf.y - 2.0, fader_w + 8.0, meter_span_h + 4.0);
        let fader_track = Rect::new(fader_x + 3.0, cal_top, 4.0, cal_h);

        Some(Self {
            show_scale,
            scale_x,
            scale_w,
            meter_rect: Rect::new(meter_x, mf.y, stereo_meter_w, mf.h),
            show_corr,
            fader_x,
            fader_w,
            cal_top,
            cal_h,
            cal_bottom,
            y_zero,
            headroom_h,
            fader_hit,
            fader_face,
            fader_track,
            gr_rect: show_gr_bar.then(|| Rect::new(gr_x, mf.y, gr_col_w, meter_span_h)),
        })
    }
}

/// Single source of truth for every painted region and hit target inside a mixer channel strip.
#[derive(Clone, Copy, Debug)]
struct StripGeometry {
    name_rect: Rect,
    alert_role_rect: Rect,
    alert_status_rect: Rect,
    role_pill: Rect,
    auto_dot: Rect,
    chip_bay: Option<Rect>,
    meters: Option<StripMetersGeometry>,
    gr_badge_pill: Option<Rect>,
    db_rect: Rect,
    pan_face: Rect,
    pan_track: Rect,
    pan_hit: Rect,
    mute_rect: Rect,
    solo_rect: Rect,
}

impl StripGeometry {
    fn measure(rect: Rect, chips: ChipGeometry, role: MixerRole, has_gr: bool) -> Option<Self> {
        let inner = rect.inset(6.0, STRIP_INSET_Y);
        if inner.h < STRIP_MIN_INNER_H {
            return None;
        }
        let (hdr, rest_after_hdr) = inner.split_top(STRIP_HEADER_H);
        let chip_bay_h = chips.bay_height();
        let (chip_bay_raw, rest) = rest_after_hdr.split_top(chip_bay_h);
        let chip_bay = (chip_bay_h > 0.0).then(|| {
            Rect::new(
                chip_bay_raw.x,
                chip_bay_raw.y + CHIP_BAY_PAD,
                chip_bay_raw.w,
                (chip_bay_raw.h - 2.0 * CHIP_BAY_PAD).max(0.0),
            )
        });
        let (meter_fader_area, bottom) = rest.split_bottom(STRIP_BOTTOM_H);

        let name_rect = Rect::new(hdr.x, hdr.y, hdr.w, 16.0);
        let pill_row = Rect::new(hdr.x + 2.0, hdr.y + 18.0, (hdr.w - 4.0).max(20.0), 15.0);
        let alert_gap = 3.0;
        let alert_role_w = (pill_row.w * 0.38).clamp(24.0, 42.0);
        let alert_status_w = (pill_row.w - alert_role_w - alert_gap).max(20.0);
        let alert_role_rect = Rect::new(pill_row.x, pill_row.y, alert_role_w, pill_row.h);
        let alert_status_rect = Rect::new(
            alert_role_rect.right() + alert_gap,
            pill_row.y,
            alert_status_w,
            pill_row.h,
        );
        let role_pill = Rect::new(hdr.x + 4.0, hdr.y + 18.0, (hdr.w - 8.0).max(20.0), 15.0);
        let auto_dot = Rect::new(
            role_pill.right() - 8.0,
            role_pill.y + role_pill.h * 0.5 - 2.5,
            5.0,
            5.0,
        );

        let (meters_region, gr_badge_pill) = if has_gr && meter_fader_area.h >= 68.0 {
            let (top, gr_area) = meter_fader_area.split_bottom(17.0);
            let pill_w = (gr_area.w - 4.0).clamp(48.0, 116.0).min(gr_area.w);
            let pill = Rect::new(
                gr_area.x + (gr_area.w - pill_w) * 0.5,
                gr_area.y + 1.0,
                pill_w,
                (gr_area.h - 2.0).max(12.0),
            );
            (top, Some(pill))
        } else {
            (meter_fader_area, None)
        };
        let meters = StripMetersGeometry::measure(meters_region, role, has_gr);

        let db_rect = Rect::new(bottom.x, bottom.y, bottom.w, 15.0);
        let pan_face = Rect::new(bottom.x, bottom.y + 16.0, bottom.w, 13.0);
        let pan_track = pan_face.inset(4.0, 3.5);
        let pan_hit = pan_track.inset(0.0, -4.0);
        let half_w = ((bottom.w - 4.0) * 0.5).max(16.0);
        let mute_rect = Rect::new(bottom.x, bottom.y + 32.0, half_w, 20.0);
        let solo_rect = Rect::new(bottom.x + half_w + 4.0, bottom.y + 32.0, half_w, 20.0);

        Some(Self {
            name_rect,
            alert_role_rect,
            alert_status_rect,
            role_pill,
            auto_dot,
            chip_bay,
            meters,
            gr_badge_pill,
            db_rect,
            pan_face,
            pan_track,
            pan_hit,
            mute_rect,
            solo_rect,
        })
    }
}

fn draw_strip(
    dl: &mut DisplayList,
    rect: Rect,
    ch: &MixerRackView,
    view: &MixerDeckView,
    deck_focused: bool,
    chips: ChipGeometry,
    theme: &Theme,
) {
    let focused_slot = ch.selected.then_some(view.focused_slot);
    let chip_scroll = if ch.selected {
        view.detail_scroll
    } else {
        view.hovered_chip_scroll
            .filter(|(rack, _)| *rack == ch.rack)
            .map_or(0, |(_, row)| row)
    };
    let slot_accent = theme.accent.focus;
    let slot_glow = theme.glow.focus_border.max(0.24);
    let fader_focused = deck_focused && focused_slot == Some(MixerSlot::Fader);
    let pan_focused = deck_focused && focused_slot == Some(MixerSlot::Pan);
    let clipped = ch.meter.is_some_and(|m| m.clipped);
    let hot = ch.meter.is_some_and(|m| m.hot && !m.clipped);
    let is_master = ch.role == MixerRole::Master;
    let boosted = ch.gain > 1.001;
    let boost_col = if is_master {
        theme.meter.clip
    } else {
        theme.meter.hot
    };
    let rcol = role_color(ch.role, theme);
    let (strip_top, strip_bot, _) = if is_master {
        theme.card_surface(theme.accent.focus, true, ch.selected && deck_focused)
    } else if ch.selected {
        theme.card_surface(rcol, true, deck_focused)
    } else {
        (
            theme.surface.elevated,
            theme.surface.recessed,
            theme.border.subtle,
        )
    };
    let border = if clipped {
        theme.focus_ring(theme.meter.clip)
    } else if ch.selected && deck_focused {
        theme.focus_ring(theme.accent.focus)
    } else if hot {
        theme.subtle_border(theme.meter.hot)
    } else if ch.selected {
        theme.subtle_border(rcol)
    } else {
        theme.border.hairline
    };
    dl.quad_full(
        rect,
        QuadStyle::gradient(strip_top, strip_bot)
            .with_radius(theme.radii.pill)
            .with_border(
                border,
                if ch.selected || clipped || hot {
                    theme.stroke.focus
                } else {
                    theme.stroke.hairline
                },
            )
            .with_emissive(if clipped {
                theme.glow.clip * 0.5
            } else if ch.selected && deck_focused {
                0.14
            } else if hot {
                0.10
            } else {
                0.0
            }),
    );
    draw_glass_top_sheen(dl, rect, theme.radii.pill + 1.0, theme.glass.highlight);
    dl.push_hit_rect(rect, HitTarget::Mixer(MixerHit::Strip(ch.rack)));

    let has_gr = ch.gr_tag.is_some();
    let Some(geom) = StripGeometry::measure(rect, chips, ch.role, has_gr) else {
        return;
    };

    if let Some(bay) = geom.chip_bay {
        let strip_rows = build_detail_rows(ch, theme);
        draw_strip_chip_bay(
            dl,
            bay,
            ch,
            &strip_rows,
            focused_slot,
            ch.selected && view.detail_follow_selection,
            chip_scroll,
            chips,
            deck_focused,
            theme,
        );
    }

    // Channel name.
    let max_c = (geom.name_rect.w / theme.char_width(theme.font.small)) as usize;
    dl.text(
        geom.name_rect,
        trim_label(&ch.name, max_c),
        theme.font.small,
        ch.selected,
        if ch.selected {
            theme.accent.focus
        } else {
            theme.text.primary
        },
        TextAlign::Center,
    );

    // Role pill + non-overlapping HOT / !CLIP indicator.
    let automated = ch.effective_gain.is_some();
    let pan_automated = ch.effective_pan.is_some();
    let any_automated = automated || pan_automated;
    let badge_font = theme.font.micro;

    if clipped || hot {
        let role_rect = geom.alert_role_rect;
        let status_rect = geom.alert_status_rect;

        let (role_bg, _, role_fg) = theme.pill_colors(rcol, false);
        if any_automated {
            dl.panel(
                role_rect,
                role_bg,
                theme.subtle_border(theme.accent.modulation),
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.subtle,
            );
        } else {
            dl.rounded(role_rect, role_bg, theme.radii.badge);
        }
        dl.text(
            role_rect,
            ch.role.short_label(),
            badge_font,
            true,
            role_fg,
            TextAlign::Center,
        );

        let (status_label, status_col, status_glow) = if clipped {
            (
                "!CLIP".to_string(),
                theme.meter.clip,
                theme.glow.clip * 0.45,
            )
        } else {
            let label = if status_rect.w >= 58.0 {
                ch.hot_badge_wide.clone()
            } else {
                "HOT".into()
            };
            (label, theme.meter.hot, 0.16)
        };
        let (st_bg, _, st_fg) = theme.pill_colors(status_col, false);
        dl.panel(
            status_rect,
            st_bg,
            theme.focus_ring(status_col),
            theme.radii.badge,
            theme.stroke.hairline,
            status_glow,
        );
        dl.text(
            status_rect,
            status_label,
            badge_font,
            true,
            st_fg,
            TextAlign::Center,
        );
    } else {
        let role_pill = geom.role_pill;
        let (role_bg, _, role_fg) = theme.pill_colors(rcol, false);
        if any_automated {
            dl.panel(
                role_pill,
                role_bg,
                theme.subtle_border(theme.accent.modulation),
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.subtle,
            );
        } else {
            dl.rounded(role_pill, role_bg, theme.radii.badge);
        }
        dl.text(
            role_pill,
            ch.role.label(),
            badge_font,
            true,
            role_fg,
            TextAlign::Center,
        );
        if any_automated {
            dl.rounded_glow(geom.auto_dot, theme.accent.modulation, 2.5, 0.65);
        }
    }

    let reduction = GrMeter::new(ch.gr_db, ch.gr_hold_db).orientation(MeterOrientation::Vertical);

    // Stereo vertical -60..+6 dBFS studio VU meter (peak + RMS + pre-fader + optional bus correlation)
    // + Fader + optional dynamics GrMeter.
    if let Some(m) = geom.meters {
        let headroom_tint = theme.translucent_tint(
            if is_master {
                theme.meter.clip
            } else {
                theme.meter.hot
            },
            0.45,
        );

        // Optional dB scale labels on wider console strips, spaced >= 12 px apart so labels never overlap.
        if m.show_scale {
            let sfont = theme.font.nano;
            let mut last_y = f32::NEG_INFINITY;
            for (norm, is_headroom, is_zero, label) in METER_SCALE_MARKS {
                if is_headroom && m.headroom_h < 13.0 {
                    continue;
                }
                let y = m.cal_bottom - m.cal_h * norm;
                let ty = (y - 5.5).clamp(m.cal_top - 1.0, m.cal_bottom - 10.5);
                if ty - last_y < 11.5 {
                    continue;
                }
                last_y = ty;
                dl.text(
                    Rect::new(m.scale_x, ty, m.scale_w, 11.0),
                    label,
                    sfont,
                    is_zero,
                    if is_zero {
                        theme.text.secondary
                    } else {
                        theme.text.muted
                    },
                    TextAlign::Right,
                );
            }
        }

        // Studio StereoMeter: L/R peak + darker inner RMS + peak-hold + pre-fader ticks + bus correlation.
        let mut sm = StereoMeter::from_norms(ch.meter_norms.unwrap_or_default())
            .hot(hot)
            .clipped(clipped)
            .is_master(is_master)
            .observed(ch.meter_norms.is_some())
            .orientation(MeterOrientation::Vertical)
            .channel_gap(2.0)
            .show_graticules(true);
        if !m.show_corr {
            sm.correlation = None;
        }
        sm.draw(dl, m.meter_rect, theme);

        // Vertical Fader track + headroom band + 0 dB detent tick + glowing trim thumb + live automated ghost fader needle.
        strip_control(
            dl,
            MixerHit::Fader(ch.rack),
            m.fader_hit,
            m.fader_face,
            fader_focused,
            theme,
        );

        let track = m.fader_track;
        dl.rounded(track, theme.meter.track_bg, 2.0);
        if m.headroom_h > 0.5 {
            dl.fill(
                Rect::new(track.x, track.y, track.w, m.headroom_h),
                headroom_tint,
            );
        }
        let gnorm = ch.gain_meter_norm;
        let fill_h = (track.h * gnorm).clamp(0.0, track.h);
        let fill_top = track.bottom() - fill_h;
        let trim_center_y = fill_top.clamp(m.cal_top + 4.0, m.cal_bottom - 4.0);
        if fill_h > 0.5 {
            let base_alpha = if automated { 0.30 } else { 0.68 };
            if boosted && fill_top < m.y_zero {
                let below_h = (track.bottom() - m.y_zero).max(0.0);
                if below_h > 0.5 {
                    dl.rounded(
                        Rect::new(track.x, m.y_zero, track.w, below_h),
                        theme.dimmed(rcol, base_alpha),
                        2.0,
                    );
                }
                let above_h = (m.y_zero - fill_top).max(0.0);
                if above_h > 0.5 {
                    dl.rounded(
                        Rect::new(track.x, fill_top, track.w, above_h),
                        theme.dimmed(
                            boost_col,
                            if automated {
                                theme.opacity.muted
                            } else {
                                theme.opacity.strong
                            },
                        ),
                        2.0,
                    );
                }
            } else {
                dl.rounded(
                    Rect::new(track.x, fill_top, track.w, fill_h),
                    theme.dimmed(rcol, base_alpha),
                    2.0,
                );
            }
        }

        let eff_fader_geom = ch.effective_gain_meter_norm.map(|eff_norm| {
            let eff_fill_h = (track.h * eff_norm).clamp(0.0, track.h);
            let eff_y = (track.bottom() - eff_fill_h).clamp(m.cal_top + 2.0, m.cal_bottom - 2.0);
            (eff_fill_h, eff_y)
        });
        if let Some((eff_fill_h, eff_y)) = eff_fader_geom {
            let ry0 = trim_center_y.min(eff_y);
            let ry1 = trim_center_y.max(eff_y);
            if ry1 - ry0 >= 1.5 {
                dl.rounded(
                    Rect::new(m.fader_x, ry0, m.fader_w, ry1 - ry0),
                    theme.translucent_tint(theme.accent.modulation, 0.72),
                    2.0,
                );
            }
            if eff_fill_h > 0.5 {
                dl.rounded_glow(
                    Rect::new(track.x, track.bottom() - eff_fill_h, track.w, eff_fill_h),
                    theme.dimmed(theme.accent.modulation, theme.opacity.strong),
                    2.0,
                    theme.glow.focus_border,
                );
            }
        }

        // Crisp 0 dB unity detent tick across the fader track (under thumb, above fill).
        dl.fill(
            Rect::new(m.fader_x, m.y_zero, m.fader_w, 1.0),
            theme.dimmed(theme.meter.zero_db, theme.opacity.subdued),
        );

        let thumb_y =
            (track.bottom() - fill_h - 4.0).clamp(m.cal_top, (m.cal_bottom - 8.0).max(m.cal_top));
        dl.panel(
            Rect::new(m.fader_x - 2.0, thumb_y, m.fader_w + 4.0, 8.0),
            if fader_focused {
                slot_accent
            } else if ch.selected {
                theme.accent.focus
            } else if automated {
                theme.text.secondary
            } else {
                theme.text.primary
            },
            theme.surface.canvas,
            2.0,
            theme.stroke.hairline,
            if ch.selected { 0.35 } else { 0.0 },
        );

        if let Some((_, eff_y)) = eff_fader_geom {
            dl.rounded_glow(
                Rect::new(m.fader_x - 3.0, eff_y - 1.5, m.fader_w + 6.0, 3.0),
                theme.accent.modulation,
                1.5,
                0.68,
            );
            dl.rounded_glow(
                Rect::new(m.fader_x - 6.0, eff_y - 2.5, 4.0, 5.0),
                theme.accent.modulation,
                2.0,
                0.75,
            );
        }
        // Studio vertical dynamics GrMeter (0..-24 dB) + peak-hold tick.
        if let Some(gr_rect) = m.gr_rect {
            reduction.draw(dl, gr_rect, theme);
        }
    }

    // Compact live GR readout pill (sits cleanly above trim dB readout, never colliding).
    if let (Some(tag), Some(pill)) = (ch.gr_tag, geom.gr_badge_pill) {
        let active_gr = reduction.active();
        let gr_text = reduction.compact_readout(tag);
        let gr_col = reduction.readout_color(theme);
        let (gr_bg, gr_border, gr_fg) = if active_gr {
            theme.pill_colors(gr_col, false)
        } else {
            (
                theme.surface.elevated,
                theme.border.subtle,
                theme.text.muted,
            )
        };
        dl.panel(
            pill,
            gr_bg,
            gr_border,
            theme.radii.badge,
            theme.stroke.hairline,
            if active_gr {
                theme.glow.active
            } else {
                theme.glow.none
            },
        );
        dl.text(
            pill,
            gr_text,
            theme.font.micro,
            active_gr,
            gr_fg,
            TextAlign::Center,
        );
    }

    // Bottom: live effective dB (when automated) or trim dB readout, centered pan bar, and M/S pills.
    let (db_text, db_col) = match &ch.effective_gain_db {
        Some(eff_db) => (format!("{eff_db} dB"), theme.accent.modulation),
        None => (
            format!("{} dB", ch.gain_db),
            if boosted {
                boost_col
            } else {
                theme.text.primary
            },
        ),
    };
    if fader_focused {
        dl.panel(
            geom.db_rect,
            theme.tint_surface(slot_accent, 0.40),
            theme.subtle_border(slot_accent),
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.none,
        );
    }
    dl.text(
        geom.db_rect,
        db_text,
        theme.font.caption,
        ch.selected || automated || boosted,
        db_col,
        TextAlign::Center,
    );

    let pan_track = geom.pan_track;
    strip_control(
        dl,
        MixerHit::Pan(ch.rack),
        geom.pan_hit,
        geom.pan_face,
        pan_focused,
        theme,
    );
    dl.panel(
        pan_track,
        theme.surface.recessed,
        theme.border.hairline,
        3.0,
        theme.stroke.hairline,
        theme.glow.none,
    );
    let mid_x = pan_track.x + pan_track.w * 0.5;
    dl.fill(
        Rect::new(mid_x - 0.5, pan_track.y - 1.5, 1.0, pan_track.h + 3.0),
        theme.dimmed(theme.text.secondary, theme.opacity.secondary),
    );
    let pan_x = (mid_x + ch.pan.clamp(-1.0, 1.0) * (pan_track.w * 0.5))
        .clamp(pan_track.x + 2.0, pan_track.right() - 2.0);
    let px0 = mid_x.min(pan_x);
    let pw = (pan_x - mid_x).abs();
    let pan_col = if pan_focused {
        slot_accent
    } else {
        theme.accent.routing
    };
    if pw >= 1.0 {
        dl.rounded_glow(
            Rect::new(px0, pan_track.y + 0.5, pw, pan_track.h - 1.0),
            theme.dimmed(
                pan_col,
                if pan_automated {
                    theme.opacity.ghost
                } else {
                    theme.opacity.solid
                },
            ),
            2.0,
            theme.glow.none,
        );
    }
    let thumb_w = if pan_focused { 5.0 } else { 4.0 };
    let thumb_pad = if pan_focused { 2.0 } else { 1.0 };
    dl.rounded_glow(
        Rect::new(
            pan_x - thumb_w * 0.5,
            pan_track.y - thumb_pad,
            thumb_w,
            pan_track.h + thumb_pad * 2.0,
        ),
        theme.dimmed(pan_col, if pan_automated { 0.55 } else { 1.0 }),
        thumb_w * 0.5,
        if pan_focused { slot_glow } else { 0.0 },
    );
    if let Some(eff_pan) = ch.effective_pan {
        let eff_x = (mid_x + eff_pan.clamp(-1.0, 1.0) * (pan_track.w * 0.5))
            .clamp(pan_track.x + 2.0, pan_track.right() - 2.0);
        let dx0 = pan_x.min(eff_x);
        let dw = (eff_x - pan_x).abs();
        if dw >= 1.5 {
            dl.rounded(
                Rect::new(dx0, pan_track.y - 1.0, dw, pan_track.h + 2.0),
                theme.translucent_tint(theme.accent.modulation, 0.85),
                2.0,
            );
        }
        let ex0 = mid_x.min(eff_x);
        let ew = (eff_x - mid_x).abs().max(2.0);
        dl.rounded_glow(
            Rect::new(ex0, pan_track.y, ew, pan_track.h),
            theme.dimmed(theme.accent.modulation, theme.opacity.strong),
            2.0,
            0.35,
        );
        dl.rounded_glow(
            Rect::new(eff_x - 2.0, pan_track.y - 2.5, 4.0, pan_track.h + 5.0),
            theme.accent.modulation,
            2.0,
            0.78,
        );
    }
    // M / S pills.
    for (rect, label, active, accent, glow, hit) in [
        (
            geom.mute_rect,
            "M",
            ch.muted,
            theme.accent.alert,
            0.35,
            MixerHit::Mute(ch.rack),
        ),
        (
            geom.solo_rect,
            "S",
            ch.solo,
            theme.accent.warning_key,
            0.30,
            MixerHit::Solo(ch.rack),
        ),
    ] {
        let (bg, border, fg) = if active {
            let (bg, _, fg) = theme.pill_colors(accent, false);
            (bg, theme.focus_ring(accent), fg)
        } else {
            (
                theme.surface.elevated,
                theme.border.subtle,
                theme.text.muted,
            )
        };
        dl.panel(
            rect,
            bg,
            border,
            theme.radii.badge,
            theme.stroke.hairline,
            if active { glow } else { 0.0 },
        );
        dl.text(
            rect,
            label,
            theme.font.caption,
            active,
            fg,
            TextAlign::Center,
        );
        dl.push_hit_rect(rect, HitTarget::Mixer(hit));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::mixer::RackRef;

    fn sample_rack(role: MixerRole, chain_fx: usize, sends: usize, ducks: usize) -> MixerRackView {
        MixerRackView {
            rack: RackRef::Rack(1),
            index: 0,
            name: "Strip".into(),
            role,
            selected: true,
            gain: 1.0,
            gain_db: "+0.0".into(),
            pan: 0.0,
            pan_label: "C".into(),
            muted: false,
            solo: false,
            route_name: "Master".into(),
            output_target: if role == MixerRole::Master {
                None
            } else {
                Some(RackRef::Master)
            },
            sends: (0..sends).map(|i| (format!("Ret{i}"), 0.25)).collect(),
            send_targets: (0..sends)
                .map(|i| (RackRef::Rack((i + 10) as u64), 0.25))
                .collect(),
            send_addresses: (0..sends)
                .map(|i| cadence_core::params::ParamRef::Send {
                    rack: RackRef::Rack(1),
                    target: (i + 10) as u64,
                })
                .collect(),
            send_controlled: vec![false; sends],
            chain: (0..chain_fx).map(|i| (format!("FX{i}"), i == 1)).collect(),
            ducks: (0..ducks).map(|i| format!("Duck{i}")).collect(),
            duck_details: (0..ducks).map(|_| (0.6, 150.0, "Kick".into())).collect(),
            duck_sources: Vec::new(),
            level_modulators: Vec::new(),
            automated_gain_scale: None,
            effective_gain: None,
            effective_gain_db: None,
            pan_modulators: Vec::new(),
            effective_pan: None,
            effective_pan_label: None,
            meter: None,
            meter_norms: None,
            gain_meter_norm: METER_ZERO_DB_NORM,
            effective_gain_meter_norm: None,
            hot_badge_wide: "HOT".into(),
            meter_detail_summary: None,
            gr_db: 0.0,
            gr_hold_db: 0.0,
            gr_tag: None,
        }
    }

    #[test]
    fn detail_stack_omits_output_on_return_and_master_and_stacks_in_slot_order() {
        let theme = Theme::cadence_dark();
        let ret = sample_rack(MixerRole::Return, 1, 0, 1);
        let ret_rows = build_detail_rows(&ret, &theme);
        assert!(
            !ret_rows.iter().any(|r| r.slot == MixerSlot::Output),
            "Return rack must omit OUT row from Mixer detail stack"
        );
        assert_eq!(
            ret_rows.iter().map(|r| r.slot).collect::<Vec<_>>(),
            vec![MixerSlot::Insert(0), MixerSlot::Duck(0)]
        );

        let master = sample_rack(MixerRole::Master, 1, 0, 0);
        let master_rows = build_detail_rows(&master, &theme);
        assert!(!master_rows.iter().any(|r| r.slot == MixerSlot::Output));

        let voice = sample_rack(MixerRole::Voice, 2, 2, 1);
        let voice_rows = build_detail_rows(&voice, &theme);
        assert_eq!(
            voice_rows.iter().map(|r| r.slot).collect::<Vec<_>>(),
            vec![
                MixerSlot::Insert(0),
                MixerSlot::Insert(1),
                MixerSlot::Send(0),
                MixerSlot::Send(1),
                MixerSlot::Output,
                MixerSlot::Duck(0),
            ]
        );

        // Render with many rows to verify scrolling, vertical stacking order, and non-empty draw list.
        let crowded = sample_rack(MixerRole::Voice, 6, 3, 2);
        let view = MixerDeckView {
            zoom: ListZoom::default(),
            racks: vec![crowded],
            selected_index: 0,
            hovered_rack: None,
            bank_follow_selection: true,
            detail_follow_selection: true,
            hovered_chip_scroll: None,
            focused_slot: MixerSlot::Duck(1),
            bank_scroll: 0,
            detail_scroll: 0,
            pending: false,
            solo_audition: false,
        };
        let mut dl = DisplayList::new(900.0, 420.0, 1.0);
        draw_mixer(
            &mut dl,
            Rect::new(0.0, 0.0, 900.0, 420.0),
            &view,
            true,
            UiModeKind::Normal,
            &theme,
        );
        assert!(
            !dl.base.commands.is_empty(),
            "Mixer draw_mixer must emit display commands for scrollable vertical stack"
        );
        let duck_ys: Vec<f32> = dl
            .base
            .texts
            .iter()
            .filter(|t| t.text.starts_with("DUCK"))
            .map(|t| t.rect.y)
            .collect();
        assert_eq!(
            duck_ys.len(),
            2,
            "expected both DUCK rows visible when scrolled to bottom"
        );
        assert!(
            duck_ys[1] > duck_ys[0],
            "DUCK rows must stack vertically top-to-bottom: {duck_ys:?}"
        );
    }

    #[test]
    fn smooth_console_scrolling_pins_master_locks_strip_widths_and_keeps_detail_height_stable() {
        let theme = Theme::cadence_dark();
        let make_console = |selected_idx: usize| -> Vec<MixerRackView> {
            let mut chs: Vec<MixerRackView> = (0..13)
                .map(|i| {
                    // Alternate empty vs heavily loaded racks to prove detail height never shifts.
                    let (ins, snd, dck) = if i % 2 == 0 { (0, 0, 0) } else { (5, 2, 1) };
                    let mut ch = sample_rack(MixerRole::Voice, ins, snd, dck);
                    ch.rack = RackRef::Rack(i as u64 + 1);
                    ch.index = i;
                    ch.name = format!("Ch{i:02}");
                    ch.selected = i == selected_idx;
                    ch
                })
                .collect();
            let mut master = sample_rack(MixerRole::Master, 1, 0, 0);
            master.rack = RackRef::Master;
            master.index = 13;
            master.name = "Master".into();
            master.selected = selected_idx == 13;
            chs.push(master);
            chs
        };

        // 1. Standard Mix split width (1060px): 13 bank + pinned Master overflows -> 9 bank + Master + `<` & `>` rails.
        let area = Rect::new(0.0, 0.0, 1075.0, 400.0);
        let layout_a = compute_strip_layout(0.0, 1060.0, 14, true, ListZoom::default());
        assert!(layout_a.master_pinned);
        assert!(layout_a.bank_overflows);
        assert_eq!(layout_a.bank_slots, 9);
        assert!(layout_a.strip_w >= MIXER_MIN_STRIP_W && layout_a.strip_w <= MIXER_MAX_STRIP_W);

        // Render at scroll 0 (Ch00 selected): Ch00..Ch08 + Master visible, `>` rail shows 4 hidden strips!
        let view0 = MixerDeckView {
            zoom: ListZoom::default(),
            racks: make_console(0),
            selected_index: 0,
            hovered_rack: None,
            bank_follow_selection: true,
            detail_follow_selection: true,
            hovered_chip_scroll: None,
            focused_slot: MixerSlot::Fader,
            bank_scroll: 0,
            detail_scroll: 0,
            pending: false,
            solo_audition: false,
        };
        let mut dl0 = DisplayList::new(1075.0, 400.0, 1.0);
        draw_mixer(&mut dl0, area, &view0, true, UiModeKind::Normal, &theme);
        assert_eq!(dl0.current_clip(), dl0.viewport);
        let texts0: Vec<&str> = dl0.base.texts.iter().map(|t| t.text.as_str()).collect();
        assert!(texts0.contains(&"Ch00") && texts0.contains(&"Ch08"));
        assert!(!texts0.contains(&"Ch09"));
        assert!(
            texts0.contains(&"Master"),
            "Master must stay pinned on right"
        );
        assert!(texts0.contains(&">") && texts0.contains(&"4"));

        // Render at scroll 2 (Ch05 selected — crowded rack with 9 detail rows):
        // Ch02..Ch10 + Master visible, `<` shows 2 hidden, `>` shows 2 hidden, and Master X/Y + detail divider Y stay IDENTICAL!
        let view2 = MixerDeckView {
            zoom: ListZoom::default(),
            racks: make_console(5),
            selected_index: 5,
            hovered_rack: None,
            bank_follow_selection: true,
            detail_follow_selection: true,
            hovered_chip_scroll: None,
            focused_slot: MixerSlot::Fader,
            bank_scroll: 2,
            detail_scroll: 0,
            pending: false,
            solo_audition: false,
        };
        let mut dl2 = DisplayList::new(1075.0, 400.0, 1.0);
        draw_mixer(&mut dl2, area, &view2, true, UiModeKind::Normal, &theme);
        let texts2: Vec<&str> = dl2.base.texts.iter().map(|t| t.text.as_str()).collect();
        assert!(texts2.contains(&"Ch02") && texts2.contains(&"Ch10"));
        assert!(!texts2.contains(&"Ch01") && !texts2.contains(&"Ch11"));
        assert!(texts2.contains(&"Master"));
        assert!(texts2.contains(&"<") && texts2.contains(&">"));
        assert!(texts2.iter().any(|t| t.contains("1-3/9")));
        assert!(
            texts2.iter().any(|t| t.starts_with("+6")),
            "crowded strip must render explicit +N overflow badge: {texts2:?}"
        );
        assert!(
            !texts2.iter().any(|t| t.starts_with("ROW: ")),
            "Mixer footer telemetry bar must stay single-line without a `ROW: ` cursor badge"
        );

        // Verify zero horizontal Master drift and zero vertical detail bounce between empty Ch00 and 9-row Ch05!
        let master_rect = |dl: &DisplayList| {
            dl.base
                .texts
                .iter()
                .find(|t| t.text == "Master")
                .expect("Master label")
                .rect
        };
        let detail_hdr_y = |dl: &DisplayList| {
            dl.base
                .texts
                .iter()
                .find(|t| t.text.contains(" · trim "))
                .expect("telemetry header")
                .rect
                .y
        };
        assert!((master_rect(&dl0).x - master_rect(&dl2).x).abs() < 0.01);
        assert!((master_rect(&dl0).w - master_rect(&dl2).w).abs() < 0.01);
        assert!(
            (detail_hdr_y(&dl0) - detail_hdr_y(&dl2)).abs() < 0.01,
            "Detail stack height must remain locked across empty vs crowded racks"
        );

        // 2. Small 4-rack project caps strips at MIXER_MAX_STRIP_W (112px) without ballooning.
        let small = compute_strip_layout(0.0, 1060.0, 4, true, ListZoom::default());
        assert!(small.master_pinned && !small.bank_overflows);
        assert!((small.strip_w - MIXER_MAX_STRIP_W).abs() < 0.01);
        assert!((small.master_x - (1060.0 - MIXER_MAX_STRIP_W)).abs() < 0.01);

        // 3. Height-responsive detail rows: compact (0), short (2), standard (3), mid (4), split (5), tall (6).
        assert_eq!(mixer_detail_visible_rows(180.0), 0);
        assert_eq!(mixer_detail_visible_rows(260.0), 2);
        assert_eq!(mixer_detail_visible_rows(340.0), 3);
        assert_eq!(mixer_detail_visible_rows(420.0), 4);
        assert_eq!(mixer_detail_visible_rows(520.0), 5);
        assert_eq!(mixer_detail_visible_rows(640.0), 6);
    }

    #[test]
    fn narrow_strip_collapse_omits_scale_and_compact_height_collapses_detail_list() {
        let theme = Theme::cadence_dark();
        let ch = sample_rack(MixerRole::Voice, 0, 0, 0);
        let view = MixerDeckView {
            zoom: ListZoom::default(),
            racks: vec![ch],
            selected_index: 0,
            hovered_rack: None,
            bank_follow_selection: true,
            detail_follow_selection: true,
            hovered_chip_scroll: None,
            focused_slot: MixerSlot::Fader,
            bank_scroll: 0,
            detail_scroll: 0,
            pending: false,
            solo_audition: false,
        };

        // 1. Standard 112px strip shows dB scale labels (`-12`, `-24`, `-48`) and the empty-strip `+ fx · snd` hint.
        let mut dl_wide = DisplayList::new(620.0, 460.0, 1.0);
        draw_mixer(
            &mut dl_wide,
            Rect::new(0.0, 0.0, 620.0, 460.0),
            &view,
            true,
            UiModeKind::Normal,
            &theme,
        );
        assert_eq!(dl_wide.current_clip(), dl_wide.viewport);
        assert!(dl_wide.base.texts.iter().any(|t| t.text == "-12"));
        assert!(dl_wide.base.texts.iter().any(|t| t.text == "+ fx · snd"));

        // 2. Narrow 4-strip bank (~88 px/strip) with GR bar collapses dB scale labels cleanly
        //    (`mf.w < core_w + 26.0` when GR column is shown).
        let mut racks_4 = Vec::new();
        for i in 0..4 {
            let mut c = sample_rack(MixerRole::Voice, 0, 0, 0);
            c.rack = RackRef::Rack(i as u64 + 1);
            c.index = i;
            c.name = format!("S{i}");
            c.selected = i == 0;
            c.gr_tag = Some("CMP");
            c.gr_db = 4.5;
            c.gr_hold_db = 6.0;
            racks_4.push(c);
        }
        let view_narrow = MixerDeckView {
            zoom: ListZoom::default(),
            racks: racks_4,
            selected_index: 0,
            hovered_rack: None,
            bank_follow_selection: true,
            detail_follow_selection: true,
            hovered_chip_scroll: None,
            focused_slot: MixerSlot::Fader,
            bank_scroll: 0,
            detail_scroll: 0,
            pending: false,
            solo_audition: false,
        };
        let mut dl_narrow = DisplayList::new(380.0, 420.0, 1.0);
        draw_mixer(
            &mut dl_narrow,
            Rect::new(0.0, 0.0, 380.0, 420.0),
            &view_narrow,
            true,
            UiModeKind::Normal,
            &theme,
        );
        assert_eq!(dl_narrow.current_clip(), dl_narrow.viewport);
        assert!(!dl_narrow.base.texts.iter().any(|t| t.text == "-12"));
        assert!(dl_narrow.base.texts.iter().any(|t| t.text == "CMP -4.5"));

        // 3. Compact deck height (< 220 px inner) collapses detail stack to telemetry header only.
        let mut dl_short = DisplayList::new(620.0, 190.0, 1.0);
        draw_mixer(
            &mut dl_short,
            Rect::new(0.0, 0.0, 620.0, 190.0),
            &view,
            true,
            UiModeKind::Normal,
            &theme,
        );
        assert_eq!(dl_short.current_clip(), dl_short.viewport);
        assert!(!dl_short.base.texts.iter().any(|t| t.text.starts_with("→ ")));

        // 4. Tiny area early-return keeps clip stack balanced.
        let mut dl_tiny = DisplayList::new(100.0, 80.0, 1.0);
        draw_mixer(
            &mut dl_tiny,
            Rect::new(0.0, 0.0, 100.0, 80.0),
            &view,
            true,
            UiModeKind::Normal,
            &theme,
        );
        assert_eq!(dl_tiny.current_clip(), dl_tiny.viewport);
    }

    #[test]
    fn hot_vs_master_clip_badges_and_effective_gain_pan_ghost_needles() {
        use cadence_core::runtime::RackMeter;

        let theme = Theme::cadence_dark();
        let mut hot_voice = sample_rack(MixerRole::Voice, 0, 0, 0);
        hot_voice.name = "Bass".into();
        hot_voice.selected = true;
        hot_voice.gain = 1.0;
        hot_voice.effective_gain = Some(0.5);
        hot_voice.effective_gain_meter_norm = Some(cadence_core::dsp::lin_to_meter_norm(0.5));
        hot_voice.effective_gain_db = Some("-6.0".into());
        hot_voice.automated_gain_scale = Some(0.5);
        hot_voice.pan = -0.25;
        hot_voice.pan_label = "L25".into();
        hot_voice.effective_pan = Some(0.65);
        hot_voice.effective_pan_label = Some("R65".into());
        hot_voice.meter = Some(RackMeter {
            rack: RackRef::Rack(1),
            input_peak: [1.35, 1.25],
            input_peak_hold: [1.45, 1.38],
            output_peak: [1.20, 1.15],
            output_peak_hold: [1.42, 1.32],
            hot: true,
            clipped: false,
            ..RackMeter::default()
        });
        hot_voice.meter_norms = hot_voice
            .meter
            .as_ref()
            .map(cadence_app::view::StereoMeterNorms::from_rack_meter);

        let mut clipped_master = sample_rack(MixerRole::Master, 0, 0, 0);
        clipped_master.rack = RackRef::Master;
        clipped_master.index = 1;
        clipped_master.name = "Master".into();
        clipped_master.selected = false;
        clipped_master.meter = Some(RackMeter {
            rack: RackRef::Master,
            input_peak: [1.30, 1.28],
            input_peak_hold: [1.40, 1.35],
            output_peak: [1.25, 1.22],
            output_peak_hold: [1.32, 1.29],
            hot: true,
            clipped: true,
            ..RackMeter::default()
        });
        clipped_master.meter_norms = clipped_master
            .meter
            .as_ref()
            .map(cadence_app::view::StereoMeterNorms::from_rack_meter);

        let view = MixerDeckView {
            zoom: ListZoom::default(),
            racks: vec![hot_voice, clipped_master],
            selected_index: 0,
            hovered_rack: None,
            bank_follow_selection: true,
            detail_follow_selection: true,
            hovered_chip_scroll: None,
            focused_slot: MixerSlot::Fader,
            bank_scroll: 0,
            detail_scroll: 0,
            pending: false,
            solo_audition: false,
        };
        let mut dl = DisplayList::new(620.0, 480.0, 1.0);
        draw_mixer(
            &mut dl,
            Rect::new(0.0, 0.0, 620.0, 480.0),
            &view,
            true,
            UiModeKind::Normal,
            &theme,
        );
        assert_eq!(dl.current_clip(), dl.viewport);

        // Hot internal Voice Rack renders `VOX` + `HOT` badge (never `!CLIP`), while Master renders `MST` + `!CLIP`.
        assert!(dl.base.texts.iter().any(|t| t.text == "VOX"));
        assert!(dl
            .base
            .texts
            .iter()
            .any(|t| t.text.starts_with("HOT") && t.color == theme.meter.hot));
        assert!(dl.base.texts.iter().any(|t| t.text == "MST"));
        assert!(dl
            .base
            .texts
            .iter()
            .any(|t| t.text == "!CLIP" && t.color == theme.meter.clip));

        // Automated gain + pan emit modulation-colored ghost needles/bars and live telemetry readouts.
        let mod_col = theme.accent.modulation;
        let mod_lin = mod_col.to_linear();
        let mod_quads = dl
            .base
            .quads
            .iter()
            .filter(|q| {
                (q.color_top[0] - mod_lin[0]).abs() < 1e-4
                    && (q.color_top[1] - mod_lin[1]).abs() < 1e-4
                    && (q.color_top[2] - mod_lin[2]).abs() < 1e-4
                    && q.params[2] > 0.5
            })
            .count();
        assert!(
            mod_quads >= 3,
            "expected glowing modulation ghost needles for effective gain and pan, got {mod_quads}"
        );
        assert!(dl
            .base
            .texts
            .iter()
            .any(|t| t.text == "-6.0 dB" && t.color == mod_col));
        assert!(dl
            .base
            .texts
            .iter()
            .any(|t| t.text.contains("live -6.0 dB") && t.text.contains("live R65")));
    }

    #[test]
    fn strip_and_mixer_geometry_scale_cleanly_across_ui_scales() {
        for scale in [0.85_f32, 1.0, 1.5] {
            let outer = Rect::new(0.0, 0.0, 900.0, 560.0);
            let inner = deck_frame_inner_rect_scaled(outer, scale);
            let design = if scale == 1.0 {
                inner
            } else {
                inner.scale(scale.recip())
            };
            assert!(
                MixerGeometry::fits(design),
                "standard mixer must fit at scale {scale}"
            );
            let geom = MixerGeometry::new(design, 5, true, ListZoom::default());
            let strip_rect = Rect::new(
                geom.layout.bank_x,
                geom.strips_area.y,
                geom.layout.strip_w,
                geom.strips_area.h,
            );
            let strip = StripGeometry::measure(strip_rect, geom.chips, MixerRole::Voice, true)
                .expect("strip geometry must fit inside mixer");
            let meters = strip.meters.expect("meters must fit in tall mixer strip");
            assert!(
                meters.fader_hit.w >= meters.fader_w + 8.0 && meters.fader_hit.h > 0.0,
                "fader hit rect must stay usable at scale {scale}"
            );
            assert!(
                strip.mute_rect.right() <= strip.solo_rect.x,
                "M and S pills must not overlap at scale {scale}"
            );
            assert!(
                strip.db_rect.bottom() <= strip.pan_face.y
                    && strip.pan_face.bottom() <= strip.mute_rect.y,
                "bottom strip controls must stack without overlap at scale {scale}"
            );

            // Minimum size guard operates inside scaled design coordinates.
            let tight_design = Rect::new(0.0, 0.0, 150.0, 110.0).scale(scale.recip());
            assert_eq!(
                MixerGeometry::fits(tight_design),
                tight_design.w >= MIXER_MIN_W && tight_design.h >= MIXER_MIN_H
            );
        }
    }
}
