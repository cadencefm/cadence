//! 4 Symmetrical Circular Orbital Corner Moon Medallions (`TL`, `TR`, `BL`, `BR`)
//! rendered in `BaseFloat` cleanly hugging the 4 corners of the Starfield sky:
//! - `TL` arc (`Alt+1`): `§ Section`, `Transport / Vamp`, and `Master / Capo` glowing circular rings
//! - `TR` arc (`Alt+2`): `△ Tonnetz` (live triad triangle), `Orbit / Scale` (concentric beat clock),
//!   and `Pocket / Swing` circular rings
//! - `BL` arc (`Alt+3`): Contextual Downstream Auto-Follow (`Filter`, `Env`, `Bus`) & Pins radial dials
//! - `BR` arc (`Alt+4`): Performance Macros & Pins radial dials
//! - Auto-ghosting (`0.14` alpha in `Map` when overlapped by `focus_id`) & tucked `~0.75×` radius
//!   in `Lens` mode with `0.0 px` overlap against the centered full-stage Lens and Arrangement Ribbon.

use crate::display::{trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitShape, HitTarget};
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::primitives::draw_mono_text_ui;
use cadence_app::view::prelude::MoonCorner;
use cadence_app::view::{CornerMoonCardView, CornerMoonsView, TonnetzMoonView};
use std::f32::consts::{PI, TAU};

/// Resting medallion radius in `Map` mode (`60 px` diameter glowing circular glass ring).
const MOON_RADIUS_MAP_PX: f32 = 30.0;
/// Tucked medallion radius in `Lens` mode (`~0.75×`, `45 px` diameter, zero Lens overlap).
const MOON_RADIUS_LENS_PX: f32 = 22.5;
/// Compact tucked radius on narrower (`< 1360 px`) viewports so Lens margins remain unobstructed.
const MOON_RADIUS_COMPACT_LENS_PX: f32 = 20.5;
/// Maximum circular medallions rendered along one corner arc.
const MAX_MEDALLIONS_PER_CORNER: usize = 4;
/// Open-bottom studio dial start angle (`135°` = bottom-left) and sweep (`270°`).
const DIAL_START_RAD: f32 = PI * 0.75;
const DIAL_SWEEP_RAD: f32 = PI * 1.50;
/// Circle outline tessellation segments.
const RING_SEGMENTS: usize = 32;
/// Dial arc tessellation segments.
const ARC_SEGMENTS: usize = 24;
/// Viewport width threshold below which tucked medallions tighten inward slightly.
const COMPACT_TUCK_WIDTH_PX: f32 = 1360.0;
/// Extra margin added around each medallion circle when computing hit/layout union bounds.
const FOCUS_RING_EXPAND_PX: f32 = 4.5;

/// Screen-space geometry of one circular corner medallion.
#[derive(Clone, Copy, Debug)]
struct MedallionSlot {
    center: [f32; 2],
    radius: f32,
}

impl MedallionSlot {
    #[inline]
    fn bounds(self) -> Rect {
        Rect::new(
            self.center[0] - self.radius,
            self.center[1] - self.radius,
            self.radius * 2.0,
            self.radius * 2.0,
        )
    }
}

/// Visual payload rendered inside one circular medallion.
enum MedallionGlyph<'a> {
    /// Glowing `270°` radial progress arc gauge + two-line centered title/value.
    RadialDial {
        top: String,
        bottom: String,
        norm: f32,
        effective_norm: Option<f32>,
    },
    /// Live Neo-Riemannian Tonnetz triangle + triad name.
    TonnetzTriangle {
        triad_label: &'a str,
        plr_hint: Option<String>,
    },
    /// Concentric mini-orbit beat clock + scale/meter readout.
    MiniOrbit { beat_phase: f32, label: String },
}

struct MedallionSpec<'a> {
    item_index: u16,
    accent: Color,
    selected: bool,
    glyph: MedallionGlyph<'a>,
}

/// Compute the bounding union rectangle for a single [`MoonCorner`]'s circular medallion arc.
#[inline]
pub fn corner_moon_rect(
    workspace_rect: Rect,
    corner: MoonCorner,
    tucked: bool,
    ui: &UiMetrics,
) -> Rect {
    corner_moon_rects(workspace_rect, tucked, ui)[corner.index()]
}

/// Compute the bounding union rectangle of each corner's circular medallion arc `[TL, TR, BL, BR]`.
/// Used by both rendering and layout invariant tests verifying `0.0 px` Lens overlap.
pub fn corner_moon_rects(workspace_rect: Rect, tucked: bool, ui: &UiMetrics) -> [Rect; 4] {
    let scale = ui.ui_scale.clamp(0.88, 1.15);
    [
        union_slots(&compute_arc_slots(
            workspace_rect,
            MoonCorner::TopLeft,
            3,
            tucked,
            scale,
        )),
        union_slots(&compute_arc_slots(
            workspace_rect,
            MoonCorner::TopRight,
            3,
            tucked,
            scale,
        )),
        union_slots(&compute_arc_slots(
            workspace_rect,
            MoonCorner::BottomLeft,
            3,
            tucked,
            scale,
        )),
        union_slots(&compute_arc_slots(
            workspace_rect,
            MoonCorner::BottomRight,
            3,
            tucked,
            scale,
        )),
    ]
}

fn union_slots(slots: &[MedallionSlot]) -> Rect {
    let Some(first) = slots.first() else {
        return Rect::ZERO;
    };
    let mut b = first.bounds();
    for s in &slots[1..] {
        let r = s.bounds();
        let x = b.x.min(r.x);
        let y = b.y.min(r.y);
        let right = b.right().max(r.right());
        let bottom = b.bottom().max(r.bottom());
        b = Rect::new(x, y, right - x, bottom - y);
    }
    b
}

/// Compute symmetrical quarter-circle orbital arc coordinates hugging `corner` of `workspace_rect`.
fn compute_arc_slots(
    workspace_rect: Rect,
    corner: MoonCorner,
    count: usize,
    tucked: bool,
    ui_scale: f32,
) -> Vec<MedallionSlot> {
    let n = count.clamp(1, MAX_MEDALLIONS_PER_CORNER);
    let compact = tucked && workspace_rect.w < COMPACT_TUCK_WIDTH_PX;
    let base_r = if compact {
        MOON_RADIUS_COMPACT_LENS_PX
    } else if tucked {
        MOON_RADIUS_LENS_PX
    } else {
        MOON_RADIUS_MAP_PX
    };
    let r = (base_r * ui_scale.clamp(0.90, 1.10)).clamp(18.0, 34.0);

    // Relative `(dx, dy)` offsets from the chosen corner inward along a graceful quarter-circle arc.
    // Tucked offsets strictly respect `dx + r < workspace_rect.w * 0.098` so centered Lenses never collide!
    let offsets: &[(f32, f32)] = if tucked {
        if compact {
            match n {
                1 => &[(42.0, 58.0)],
                2 => &[(34.0, 108.0), (84.0, 56.0)],
                3 => &[(32.0, 150.0), (54.0, 100.0), (92.0, 54.0)],
                _ => &[(30.0, 184.0), (48.0, 134.0), (74.0, 86.0), (102.0, 44.0)],
            }
        } else {
            match n {
                1 => &[(46.0, 62.0)],
                2 => &[(38.0, 118.0), (96.0, 58.0)],
                3 => &[(36.0, 156.0), (64.0, 100.0), (110.0, 48.0)],
                _ => &[(34.0, 194.0), (56.0, 140.0), (86.0, 88.0), (118.0, 44.0)],
            }
        }
    } else {
        match n {
            1 => &[(54.0, 72.0)],
            2 => &[(48.0, 138.0), (118.0, 72.0)],
            3 => &[(48.0, 188.0), (90.0, 122.0), (146.0, 68.0)],
            _ => &[(46.0, 224.0), (82.0, 160.0), (128.0, 104.0), (184.0, 62.0)],
        }
    };

    let (min_x, max_x) = (workspace_rect.x + r + 8.0, workspace_rect.right() - r - 8.0);
    let (min_y, max_y) = (
        workspace_rect.y + r + 8.0,
        workspace_rect.bottom() - r - 8.0,
    );

    let mut slots: Vec<MedallionSlot> = offsets
        .iter()
        .take(n)
        .map(|&(dx, dy)| {
            let (cx, cy) = match corner {
                MoonCorner::TopLeft => (workspace_rect.x + dx, workspace_rect.y + dy),
                MoonCorner::TopRight => (workspace_rect.right() - dx, workspace_rect.y + dy),
                MoonCorner::BottomLeft => (workspace_rect.x + dx, workspace_rect.bottom() - dy),
                MoonCorner::BottomRight => {
                    (workspace_rect.right() - dx, workspace_rect.bottom() - dy)
                }
            };
            MedallionSlot {
                center: [
                    cx.clamp(min_x, max_x.max(min_x)),
                    cy.clamp(min_y, max_y.max(min_y)),
                ],
                radius: r,
            }
        })
        .collect();
    // Top-right orders primary Tonnetz medallion highest (closest to top corner), descending to Pocket.
    if matches!(corner, MoonCorner::TopRight) {
        slots.reverse();
    }
    slots
}

/// Render all 4 circular orbital Corner Moon medallion arcs cleanly inside `workspace_rect` (`BaseFloat`).
pub fn draw_corner_moons(
    dl: &mut DisplayList,
    workspace_rect: Rect,
    moons: &CornerMoonsView,
    ui: &UiMetrics,
    theme: &Theme,
) {
    if workspace_rect.is_empty() {
        return;
    }

    dl.with_clip(workspace_rect, |dl| {
        let tl_specs = build_tl_specs(&moons.top_left, theme);
        draw_corner_arc(dl, workspace_rect, &moons.top_left, &tl_specs, ui, theme);

        let tr_specs = build_tr_specs(&moons.top_right, &moons.tonnetz, theme);
        draw_corner_arc(dl, workspace_rect, &moons.top_right, &tr_specs, ui, theme);

        let bl_specs = build_bl_specs(&moons.bottom_left, theme);
        draw_corner_arc(dl, workspace_rect, &moons.bottom_left, &bl_specs, ui, theme);

        let br_specs = build_br_specs(&moons.bottom_right, theme);
        draw_corner_arc(
            dl,
            workspace_rect,
            &moons.bottom_right,
            &br_specs,
            ui,
            theme,
        );
    });
}

fn build_tl_specs<'a>(moon: &'a CornerMoonCardView, theme: &Theme) -> Vec<MedallionSpec<'a>> {
    let mut specs = Vec::with_capacity(3);
    // 0: Active Section ring (`§ Intro` / `§ Verse¹` / `§ Sec 1`)
    let sec_lbl = format!("§ {}", compact_section_label(&moon.subtitle));
    let transport_val = moon
        .items
        .first()
        .map_or("READY", |it| it.value_text.as_str());
    specs.push(MedallionSpec {
        item_index: 0,
        accent: theme.accent.routing,
        selected: moon.items.first().is_some_and(|i| i.selected),
        glyph: MedallionGlyph::RadialDial {
            top: sec_lbl,
            bottom: if transport_val.eq_ignore_ascii_case("PLAYING") {
                "PLAY".into()
            } else {
                "STOP".into()
            },
            norm: moon.items.first().and_then(|i| i.norm).unwrap_or(0.35),
            effective_norm: None,
        },
    });

    // 1: Vamp / Volta ring
    if let Some(vamp) = moon.items.get(2) {
        let vamp_on = vamp.value_text.eq_ignore_ascii_case("ON");
        specs.push(MedallionSpec {
            item_index: 2,
            accent: if vamp_on {
                theme.accent.edit
            } else {
                theme.accent.warning_key
            },
            selected: vamp.selected,
            glyph: MedallionGlyph::RadialDial {
                top: "Vamp".into(),
                bottom: vamp.value_text.clone(),
                norm: if vamp_on { 1.0 } else { 0.18 },
                effective_norm: None,
            },
        });
    }

    // 2: Master level or Capo ring
    if let Some(capo) = moon.items.get(3) {
        specs.push(MedallionSpec {
            item_index: 3,
            accent: theme.accent.modulation,
            selected: capo.selected,
            glyph: MedallionGlyph::RadialDial {
                top: "Capo".into(),
                bottom: compact_moon_value(&capo.value_text),
                norm: 0.65,
                effective_norm: None,
            },
        });
    } else if let Some(master) = moon.items.get(1) {
        specs.push(MedallionSpec {
            item_index: 1,
            accent: theme.accent.focus,
            selected: master.selected,
            glyph: MedallionGlyph::RadialDial {
                top: "Master".into(),
                bottom: compact_moon_value(&master.value_text),
                norm: master.norm.unwrap_or(0.5),
                effective_norm: master.effective_norm,
            },
        });
    }
    specs
}

fn build_tr_specs<'a>(
    moon: &'a CornerMoonCardView,
    tonnetz: &'a TonnetzMoonView,
    theme: &Theme,
) -> Vec<MedallionSpec<'a>> {
    let plr_hint = moon.focused.then(|| {
        format!(
            "P:{} L:{} R:{}",
            tonnetz.p_label, tonnetz.l_label, tonnetz.r_label
        )
    });
    // Swing normalized `0..0.5` -> `0..1`
    let swing_pct: f32 = tonnetz
        .swing_label
        .trim_end_matches('%')
        .parse::<f32>()
        .unwrap_or(8.0);
    let swing_norm = (swing_pct / 50.0).clamp(0.10, 1.0);

    vec![
        // 0: Live Neo-Riemannian Tonnetz Triangle ring
        MedallionSpec {
            item_index: 0,
            accent: theme.starfield.tonnetz_active,
            selected: moon.items.first().is_some_and(|i| i.selected),
            glyph: MedallionGlyph::TonnetzTriangle {
                triad_label: &tonnetz.triad_label,
                plr_hint,
            },
        },
        // 1: Concentric Beat-Phase Orbit + Scale ring
        MedallionSpec {
            item_index: 1,
            accent: theme.accent.routing,
            selected: moon.items.get(1).is_some_and(|i| i.selected),
            glyph: MedallionGlyph::MiniOrbit {
                beat_phase: tonnetz.beat_phase,
                label: compact_scale_label(&tonnetz.scale_label),
            },
        },
        // 2: Pocket / Swing dial ring
        MedallionSpec {
            item_index: 2,
            accent: theme.accent.playhead,
            selected: moon.items.get(2).is_some_and(|i| i.selected),
            glyph: MedallionGlyph::RadialDial {
                top: "Pocket".into(),
                bottom: format!("Sw {}", tonnetz.swing_label),
                norm: swing_norm,
                effective_norm: None,
            },
        },
    ]
}

fn build_bl_specs<'a>(moon: &'a CornerMoonCardView, theme: &Theme) -> Vec<MedallionSpec<'a>> {
    if moon.items.is_empty() {
        return vec![MedallionSpec {
            item_index: 0,
            accent: theme.accent.routing,
            selected: false,
            glyph: MedallionGlyph::RadialDial {
                top: "Chain".into(),
                bottom: "[z] Pin".into(),
                norm: 0.25,
                effective_norm: None,
            },
        }];
    }
    let palette = [
        theme.accent.edit,
        theme.accent.warning_key,
        theme.accent.modulation,
        theme.accent.focus,
    ];
    moon.items
        .iter()
        .take(MAX_MEDALLIONS_PER_CORNER)
        .enumerate()
        .map(|(idx, item)| {
            // Shorten `"Poly Filter · Cutoff"` -> `"Poly Flt"` cleanly for circular ring fit.
            let node_part = item.label.split('·').next().unwrap_or(&item.label).trim();
            MedallionSpec {
                item_index: idx as u16,
                accent: palette[idx % palette.len()],
                selected: item.selected,
                glyph: MedallionGlyph::RadialDial {
                    top: compact_node_label(node_part),
                    bottom: compact_moon_value(&item.value_text),
                    norm: item.norm.unwrap_or(0.5),
                    effective_norm: item.effective_norm,
                },
            }
        })
        .collect()
}

fn build_br_specs<'a>(moon: &'a CornerMoonCardView, theme: &Theme) -> Vec<MedallionSpec<'a>> {
    if moon.items.is_empty() {
        return vec![MedallionSpec {
            item_index: 0,
            accent: theme.accent.modulation,
            selected: false,
            glyph: MedallionGlyph::RadialDial {
                top: "Macros".into(),
                bottom: "0".into(),
                norm: 0.15,
                effective_norm: None,
            },
        }];
    }
    let palette = [
        theme.accent.playhead,
        theme.accent.alert,
        theme.accent.routing,
        theme.accent.modulation,
    ];
    moon.items
        .iter()
        .take(MAX_MEDALLIONS_PER_CORNER)
        .enumerate()
        .map(|(idx, item)| {
            let short = item.label.split_whitespace().next().unwrap_or(&item.label);
            MedallionSpec {
                item_index: idx as u16,
                accent: palette[idx % palette.len()],
                selected: item.selected,
                glyph: MedallionGlyph::RadialDial {
                    top: short_moon_token(short, 7),
                    bottom: compact_moon_value(&item.value_text),
                    norm: item.norm.unwrap_or(0.5),
                    effective_norm: item.effective_norm,
                },
            }
        })
        .collect()
}

fn draw_corner_arc(
    dl: &mut DisplayList,
    workspace_rect: Rect,
    moon: &CornerMoonCardView,
    specs: &[MedallionSpec<'_>],
    ui: &UiMetrics,
    theme: &Theme,
) {
    let alpha = moon.alpha.clamp(0.14, 1.0);
    let slots = compute_arc_slots(
        workspace_rect,
        moon.corner,
        specs.len(),
        moon.tucked,
        ui.ui_scale,
    );

    // 1. Delicate dashed crescent tether linking the corner's circular satellites.
    if slots.len() >= 2 {
        let tether_col = if moon.focused {
            theme.accent.edit.with_alpha(0.42 * alpha)
        } else {
            theme.starfield.moon_tether.with_alpha(alpha)
        };
        for pair in slots.windows(2) {
            draw_dashed_segment(
                dl,
                pair[0].center,
                pair[1].center,
                1.15,
                tether_col,
                2.5,
                5.5,
            );
        }
    }

    // 2. Render each circular orbital glass medallion & co-emit exact `HitShape::Circle`.
    let corner_idx = moon.corner.index() as u8;
    for (slot, spec) in slots.iter().zip(specs.iter()) {
        draw_single_medallion(dl, *slot, spec, moon.focused, alpha, ui, theme);
        dl.push_hit(
            HitTarget::CornerMoon {
                quadrant: corner_idx,
                index: usize::from(spec.item_index),
            },
            HitShape::Circle {
                center: slot.center,
                radius: slot.radius + 3.0,
            },
        );
    }

    // 3. If focused via `Alt+1..4` / `Tab`, show a whisper-subtle corner badge for Tonnetz P/L/R if applicable.
    if moon.focused {
        if let Some((
            slot,
            MedallionSpec {
                glyph:
                    MedallionGlyph::TonnetzTriangle {
                        plr_hint: Some(hint),
                        ..
                    },
                ..
            },
        )) = slots.first().zip(specs.first())
        {
            let fz = (ui.font.micro * 0.90).clamp(8.0, 9.5);
            let hw = (ui.text_width(hint, fz) + 10.0).ceil();
            let hh = fz + 6.0;
            let hx = (slot.center[0] - hw * 0.5)
                .clamp(workspace_rect.x + 8.0, workspace_rect.right() - hw - 8.0);
            let hy = (slot.center[1] + slot.radius + 5.0).min(workspace_rect.bottom() - hh - 6.0);
            dl.quad(
                Rect::new(hx, hy, hw, hh),
                QuadStyle::gradient(
                    theme.dimmed(theme.starfield.moon_fill_top, alpha),
                    theme.dimmed(theme.starfield.moon_fill_bottom, alpha),
                )
                .with_radius(hh * 0.5)
                .with_border(theme.accent.edit.with_alpha(0.70 * alpha), 1.0),
            );
            draw_mono_text_ui(
                dl,
                Rect::new(hx + 4.0, hy, hw - 8.0, hh),
                hint,
                fz,
                true,
                theme.text.primary.with_alpha(alpha),
                TextAlign::Center,
                ui,
            );
        }
    }
}

fn draw_single_medallion(
    dl: &mut DisplayList,
    slot: MedallionSlot,
    spec: &MedallionSpec<'_>,
    corner_focused: bool,
    alpha: f32,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let [cx, cy] = slot.center;
    let r = slot.radius;
    let m_scale = (r / MOON_RADIUS_MAP_PX).clamp(0.68, 1.10);
    let is_sel = corner_focused && spec.selected;
    let is_light = theme.is_light();

    // Smooth single-quad analytical radial glow behind the circular medallion (zero Mach bands!).
    let (glow_r, glow_col, glow_emissive) = if is_sel {
        (
            r + 18.0 * m_scale,
            theme
                .accent
                .edit
                .with_alpha((if is_light { 0.30 } else { 0.46 }) * alpha),
            if is_light { 0.10 } else { 0.36 },
        )
    } else if corner_focused {
        (
            r + 12.0 * m_scale,
            spec.accent
                .with_alpha((if is_light { 0.20 } else { 0.30 }) * alpha),
            if is_light { 0.05 } else { 0.18 },
        )
    } else {
        (
            r + 8.5 * m_scale,
            spec.accent
                .with_alpha((if is_light { 0.08 } else { 0.14 }) * alpha),
            if is_light { 0.0 } else { 0.08 },
        )
    };
    dl.quad(
        Rect::new(cx - glow_r, cy - glow_r, glow_r * 2.0, glow_r * 2.0),
        QuadStyle::radial_glow(glow_col, glow_r, glow_emissive),
    );
    if is_sel {
        draw_circle_ring(
            dl,
            [cx, cy],
            r + FOCUS_RING_EXPAND_PX * m_scale,
            1.6,
            theme.accent.edit.with_alpha(0.88 * alpha),
        );
    }

    // Circular 2-stop obsidian/studio-light glass disc body + domain-colored hairline rim.
    let top_tint = if is_light { 0.05 } else { 0.09 };
    let fill_top = theme.dimmed(
        theme.starfield.moon_fill_top.mix(spec.accent, top_tint),
        alpha,
    );
    let fill_bot = theme.dimmed(theme.starfield.moon_fill_bottom, alpha);
    dl.quad(
        Rect::new(cx - r, cy - r, r * 2.0, r * 2.0),
        QuadStyle::gradient(fill_top, fill_bot)
            .with_radius(r)
            .with_border(
                spec.accent
                    .with_alpha((if is_sel { 0.95 } else { 0.65 }) * alpha),
                if is_sel { 1.65 } else { 1.25 },
            ),
    );
    // Subtle inner upper crescent specular highlight along the top glass arc.
    draw_arc(
        dl,
        [cx, cy],
        (r - 1.5).max(4.0),
        -PI * 0.78,
        -PI * 0.22,
        1.0,
        theme.dimmed(theme.starfield.card_sheen, alpha),
        0.0,
    );

    match &spec.glyph {
        MedallionGlyph::TonnetzTriangle { triad_label, .. } => {
            // Crisp glowing Tonnetz triangle inside top two-thirds of the circular ring
            let top = [cx, cy - 12.5 * m_scale];
            let left = [cx - 10.5 * m_scale, cy + 4.5 * m_scale];
            let right = [cx + 10.5 * m_scale, cy + 4.5 * m_scale];
            let tri_col = spec.accent.with_alpha(alpha);
            dl.stroke_pts(&[top, left, right, top], 1.45 * m_scale, tri_col, 0.25);
            for pt in [top, left, right] {
                let dr = 2.0 * m_scale;
                dl.quad(
                    Rect::new(pt[0] - dr, pt[1] - dr, dr * 2.0, dr * 2.0),
                    QuadStyle::solid(tri_col).with_radius(dr),
                );
            }
            let fz = (ui.font.micro * 0.90 * m_scale).clamp(7.2, 9.6);
            draw_mono_text_ui(
                dl,
                Rect::new(
                    cx - r + 4.0,
                    cy + 8.0 * m_scale,
                    (r - 4.0) * 2.0,
                    12.0 * m_scale,
                ),
                triad_label,
                fz,
                true,
                theme.text.primary.with_alpha(alpha),
                TextAlign::Center,
                ui,
            );
        }
        MedallionGlyph::MiniOrbit { beat_phase, label } => {
            // Concentric dual rings + emerald beat-phase clock hand
            let ocy = cy - 4.0 * m_scale;
            let r1 = 11.5 * m_scale;
            let r2 = 7.0 * m_scale;
            draw_circle_ring(
                dl,
                [cx, ocy],
                r1,
                1.15,
                spec.accent.with_alpha(0.55 * alpha),
            );
            draw_circle_ring(
                dl,
                [cx, ocy],
                r2,
                1.0,
                theme.accent.modulation.with_alpha(0.45 * alpha),
            );
            let ang = beat_phase.fract() * TAU - PI * 0.5;
            dl.stroke_pts(
                &[[cx, ocy], [cx + ang.cos() * r1, ocy + ang.sin() * r1]],
                1.6 * m_scale,
                theme.accent.playhead.with_alpha(alpha),
                0.35,
            );
            let fz = fit_medallion_font(
                label,
                (r - 3.5) * 2.0,
                (ui.font.micro * 0.86 * m_scale).clamp(7.0, 9.0),
                ui,
            );
            draw_mono_text_ui(
                dl,
                Rect::new(
                    cx - r + 3.5,
                    cy + 9.0 * m_scale,
                    (r - 3.5) * 2.0,
                    11.0 * m_scale,
                ),
                label,
                fz,
                true,
                theme.text.secondary.with_alpha(alpha),
                TextAlign::Center,
                ui,
            );
        }
        MedallionGlyph::RadialDial {
            top,
            bottom,
            norm,
            effective_norm,
        } => {
            // `270°` radial progress arc gauge hugging the inner circumference!
            let gauge_r = (r - 3.6 * m_scale).max(10.0);
            let track_col = spec.accent.with_alpha(0.18 * alpha);
            draw_arc(
                dl,
                [cx, cy],
                gauge_r,
                DIAL_START_RAD,
                DIAL_START_RAD + DIAL_SWEEP_RAD,
                2.2 * m_scale,
                track_col,
                0.0,
            );
            let base_n = norm.clamp(0.04, 1.0);
            draw_arc(
                dl,
                [cx, cy],
                gauge_r,
                DIAL_START_RAD,
                DIAL_START_RAD + DIAL_SWEEP_RAD * base_n,
                2.4 * m_scale,
                spec.accent.with_alpha(alpha),
                0.24,
            );
            if let Some(eff) = effective_norm {
                if (eff - norm).abs() > 0.015 {
                    draw_arc(
                        dl,
                        [cx, cy],
                        (gauge_r - 3.2 * m_scale).max(6.0),
                        DIAL_START_RAD,
                        DIAL_START_RAD + DIAL_SWEEP_RAD * eff.clamp(0.04, 1.0),
                        1.6 * m_scale,
                        theme.accent.modulation.with_alpha(alpha * 0.90),
                        0.28,
                    );
                }
            }

            let inner_w = (r * 1.68).max(20.0);
            let top_fz = fit_medallion_font(
                top,
                inner_w,
                (ui.font.micro * 0.88 * m_scale).clamp(7.0, 9.4),
                ui,
            );
            let bot_fz = fit_medallion_font(
                bottom,
                inner_w,
                (ui.font.micro * 0.86 * m_scale).clamp(6.8, 9.2),
                ui,
            );
            draw_mono_text_ui(
                dl,
                Rect::new(
                    cx - inner_w * 0.5,
                    cy - 10.5 * m_scale,
                    inner_w,
                    11.0 * m_scale,
                ),
                top,
                top_fz,
                true,
                theme.text.primary.with_alpha(alpha),
                TextAlign::Center,
                ui,
            );
            draw_mono_text_ui(
                dl,
                Rect::new(
                    cx - inner_w * 0.5,
                    cy + 1.5 * m_scale,
                    inner_w,
                    11.0 * m_scale,
                ),
                bottom,
                bot_fz,
                true,
                spec.accent.with_alpha(alpha),
                TextAlign::Center,
                ui,
            );
        }
    }
}

#[inline]
fn fit_medallion_font(text: &str, avail_w: f32, preferred_fz: f32, ui: &UiMetrics) -> f32 {
    let chars = text.chars().count();
    if chars == 0 {
        return preferred_fz;
    }
    let usable = (avail_w - 2.2).max(8.0);
    let needed = chars as f32 * preferred_fz * ui.advance_em;
    if needed <= usable {
        preferred_fz
    } else {
        (usable / (chars as f32 * ui.advance_em.max(0.45))).clamp(6.0, preferred_fz)
    }
}

/// Format a parameter/meter readout so units like `"-11.9 dB"` or `"1.85 kHz"` fit cleanly
/// inside circular medallions without chopping trailing unit letters (`"-11.9dB"`).
fn compact_moon_value(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() < 7 {
        return trimmed.to_string();
    }
    let compacted = trimmed
        .replace(" dB", "dB")
        .replace(" kHz", "kHz")
        .replace(" Hz", "Hz")
        .replace(" ms", "ms")
        .replace(" st", "st")
        .replace(" oct", "oct");
    if compacted.chars().count() <= 8 {
        compacted
    } else {
        trim_label(&compacted, 8)
    }
}

fn compact_scale_label(scale: &str) -> String {
    let abbreviated = scale
        .replace("Minor", "min")
        .replace("Major", "maj")
        .replace("Dorian", "dor")
        .replace("Phrygian", "phr")
        .replace("Lydian", "lyd")
        .replace("Mixolydian", "mix")
        .replace("Pentatonic", "pent");
    short_moon_token(&abbreviated, 7)
}

fn compact_section_label(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.chars().count() <= 6 {
        return trimmed.to_string();
    }
    let abbreviated = trimmed
        .replace("Section ", "Sec ")
        .replace("Section", "Sec")
        .replace("Turnaround", "Turn")
        .replace("Chorus", "Chor")
        .replace("Bridge", "Brdg");
    if abbreviated.chars().count() <= 6 {
        abbreviated
    } else {
        trim_label(&abbreviated, 6)
    }
}

fn compact_node_label(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.chars().count() <= 8 {
        return trimmed.to_string();
    }
    let words: Vec<&str> = trimmed.split_whitespace().collect();
    if words.len() >= 2 {
        let a = short_moon_token(words[0], 4);
        let b = short_moon_token(words[1], 3);
        return format!("{a} {b}");
    }
    trim_label(trimmed, 8)
}

fn short_moon_token(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        text.to_string()
    } else {
        text.chars().take(max_chars).collect()
    }
}

fn draw_circle_ring(dl: &mut DisplayList, center: [f32; 2], radius: f32, width: f32, color: Color) {
    let mut pts = Vec::with_capacity(RING_SEGMENTS + 1);
    for i in 0..=RING_SEGMENTS {
        let ang = (i as f32 / RING_SEGMENTS as f32) * TAU;
        pts.push([
            center[0] + ang.cos() * radius,
            center[1] + ang.sin() * radius,
        ]);
    }
    dl.stroke_pts(&pts, width, color, 0.0);
}

#[allow(clippy::too_many_arguments)]
fn draw_arc(
    dl: &mut DisplayList,
    center: [f32; 2],
    radius: f32,
    start_rad: f32,
    end_rad: f32,
    width: f32,
    color: Color,
    emissive: f32,
) {
    let mut pts = Vec::with_capacity(ARC_SEGMENTS + 1);
    for i in 0..=ARC_SEGMENTS {
        let u = i as f32 / ARC_SEGMENTS as f32;
        let ang = start_rad + (end_rad - start_rad) * u;
        pts.push([
            center[0] + ang.cos() * radius,
            center[1] + ang.sin() * radius,
        ]);
    }
    dl.stroke_pts(&pts, width, color, emissive);
}

fn draw_dashed_segment(
    dl: &mut DisplayList,
    a: [f32; 2],
    b: [f32; 2],
    width: f32,
    color: Color,
    dash: f32,
    gap: f32,
) {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len = dx.hypot(dy);
    if len < 1.0 {
        return;
    }
    let ux = dx / len;
    let uy = dy / len;
    let mut d = 0.0;
    while d < len {
        let d1 = (d + dash).min(len);
        dl.stroke_pts(
            &[
                [a[0] + ux * d, a[1] + uy * d],
                [a[0] + ux * d1, a[1] + uy * d1],
            ],
            width,
            color,
            0.0,
        );
        d += dash + gap;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::AudioTelemetry;
    use cadence_app::{App, MemoryHostIo};
    use std::sync::Arc;

    #[test]
    fn corner_moons_render_circular_medallions_and_co_emit_circle_hit_targets() {
        let app = App::with_host_io(Arc::new(MemoryHostIo::new("/virtual")));
        let view = app.workspace_view(&AudioTelemetry::default());
        let theme = Theme::cadence_dark();
        let mut dl = DisplayList::new(1440.0, 900.0, 1.0);
        let ui = UiMetrics::for_family(dl.viewport, 1.0, view.font_family);
        let ws = Rect::new(0.0, 36.0, 1440.0, 838.0);
        draw_corner_moons(&mut dl, ws, &view.moons, &ui, &theme);

        assert_eq!(dl.clip_depth(), 1);
        for corner_idx in 0..4u8 {
            assert!(
                dl.hits.regions().iter().any(|h| matches!(
                    (&h.target, &h.shape),
                    (
                        HitTarget::CornerMoon { quadrant, .. },
                        HitShape::Circle { .. }
                    ) if *quadrant == corner_idx
                )),
                "Corner {corner_idx} must emit HitShape::Circle HitTarget::CornerMoon"
            );
        }
    }

    #[test]
    fn compact_moon_value_preserves_trailing_units_without_truncating_db() {
        assert_eq!(compact_moon_value("-11.9 dB"), "-11.9dB");
        assert_eq!(compact_moon_value("-2.4 dB"), "-2.4dB");
        assert_eq!(compact_moon_value("-118.2 dB"), "-118.2dB");
        assert_eq!(compact_moon_value("1.85 kHz"), "1.85kHz");
        assert_eq!(compact_moon_value("440 Hz"), "440 Hz");
        assert_eq!(compact_moon_value("62%"), "62%");

        let vp = Rect::new(0.0, 0.0, 1440.0, 900.0);
        let ui = UiMetrics::for_family(vp, 1.0, cadence_app::view::prelude::FontFamily::default());
        for r in [
            MOON_RADIUS_MAP_PX,
            MOON_RADIUS_LENS_PX,
            MOON_RADIUS_COMPACT_LENS_PX,
        ] {
            let inner_w = r * 1.68;
            let fz = fit_medallion_font("-11.9dB", inner_w, 8.2, &ui);
            let cols = ui.max_chars(inner_w - 2.0, fz);
            assert_eq!(
                trim_label("-11.9dB", cols),
                "-11.9dB",
                "medallion radius {r} must fit '-11.9dB' untruncated"
            );
        }
    }
}
