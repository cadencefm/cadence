//! Translucent glass bottom Jam Performance Deck (`JamHudView`): 13-key chromatic piano
//! (`z..m,`), `1..8` diatonic scale-degree pads with inline `[key]` Scale/Chord hints,
//! `Poly` / `NodeBody::Split` drum kit target rig pill, octave, velocity, `Accent`, and `Record`.

use crate::display::{DisplayList, QuadStyle, Rect, TextAlign};
use crate::icon::IconId;
use crate::metrics::UiMetrics;
use crate::theme::Theme;
use crate::widgets::primitives::{
    draw_glass_top_sheen, draw_mono_text_ui, draw_norm_gauge, draw_pill_ui, draw_safe_tag_ui,
    measure_capsule_width_ui, NormGaugeSpec, PillStyle,
};
use cadence_app::view::prelude::ChordVoicing;
use cadence_app::view::JamHudView;
use cadence_app::CHROMATIC_JAM_KEYS;

/// Base logical height of the docked bottom Jam Performance Deck at `ui_scale == 1.0`.
pub const JAM_HUD_H: f32 = 136.0;

/// Compute the scaled logical height of the docked bottom Jam Performance Deck.
#[inline]
pub fn jam_hud_height(ui: &UiMetrics) -> f32 {
    (JAM_HUD_H * ui.ui_scale).round()
}

/// Named SPOT geometry & styling constants (logical pixels).
const DECK_OUTER_PAD_X: f32 = 10.0;
const DECK_OUTER_PAD_Y: f32 = 5.0;
const DECK_INNER_PAD_X: f32 = 16.0;
const DECK_INNER_PAD_Y: f32 = 10.0;
const DECK_RADIUS: f32 = 12.0;
const DECK_SHADOW_OFFSET_Y: f32 = 3.0;
const DECK_RAIL_W: f32 = 2.5;
const DECK_RAIL_INSET_Y: f32 = 10.0;
const DECK_SHEEN_INSET_X: f32 = 12.0;
const DECK_COL_GAP: f32 = 18.0;
const PIANO_W_RATIO: f32 = 0.33;
const PIANO_MIN_W: f32 = 240.0;
const PIANO_MAX_W: f32 = 390.0;
const RIG_W_RATIO: f32 = 0.31;
const RIG_MIN_W: f32 = 230.0;
const RIG_MAX_W: f32 = 380.0;
const WHITE_KEY_GAP: f32 = 2.0;
const WHITE_KEY_MIN_W: f32 = 18.0;
const BLACK_KEY_W_RATIO: f32 = 0.64;
const BLACK_KEY_MIN_W: f32 = 14.0;
const BLACK_KEY_H_RATIO: f32 = 0.56;
const BLACK_KEY_MIN_H: f32 = 38.0;
const DEGREE_HDR_H: f32 = 24.0;
const DEGREE_KEYCAP_H: f32 = 18.0;
const DEGREE_PADS_GAP_Y: f32 = 10.0;
const DEGREE_PAD_GAP_X: f32 = 5.0;
const DEGREE_PAD_RADIUS: f32 = 6.0;
const RIG_ROW1_H: f32 = 28.0;
const RIG_ROW2_H: f32 = 24.0;
const RIG_ROW_GAP: f32 = 9.0;
const RIG_ICON_SIZE: f32 = 11.0;
const RIG_PILL_PAD_X: f32 = 8.0;
const VEL_GAUGE_H: f32 = 8.0;
const VEL_DEFAULT_NORM: f32 = 0.80;

const WHITE_SEMITONES: [u8; 8] = [0, 2, 4, 5, 7, 9, 11, 12];
/// `(semitone_offset, preceding_white_key_index)`
const BLACK_SEMITONES: [(u8, usize); 5] = [(1, 0), (3, 1), (6, 3), (8, 4), (10, 5)];
const ROMAN_DEGREES: [&str; 8] = ["I", "II", "III", "IV", "V", "VI", "VII", "VIII"];

fn chord_voicing_label(v: ChordVoicing) -> &'static str {
    match v {
        ChordVoicing::Single => "Single",
        ChordVoicing::Fifth => "5th",
        ChordVoicing::Triad => "Triad",
        ChordVoicing::TriadInv1 => "Triad 1st",
        ChordVoicing::TriadInv2 => "Triad 2nd",
        ChordVoicing::Seventh => "7th",
        ChordVoicing::Ninth => "9th",
        ChordVoicing::Spread => "Spread",
    }
}

/// Extract clean scale name from `JamHudView.scale_label` whether it arrives as
/// `"C4 Minor [1..8] · [/] Triad"` (projected by `JamController::inline_scale_chord_hint`)
/// or plain `"C4 Minor"`.
fn clean_scale_name(raw: &str) -> &str {
    let head = raw.split(" · ").next().unwrap_or(raw).trim();
    head.strip_suffix("[1..8]").map_or(head, str::trim)
}

/// Render the glass floating Jam Performance Deck.
pub fn draw_jam_hud(
    dl: &mut DisplayList,
    rect: Rect,
    jam: &JamHudView,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }
    dl.with_clip(rect, |dl| {
        let deck = rect.inset(DECK_OUTER_PAD_X, DECK_OUTER_PAD_Y);
        let shadow = Rect::new(
            deck.x - 1.0,
            deck.y + DECK_SHADOW_OFFSET_Y,
            deck.w + 2.0,
            deck.h,
        );
        dl.rounded(shadow, theme.scrim(0.28), DECK_RADIUS + 1.0);

        let rim = if theme.is_light() {
            theme.border.hairline
        } else {
            theme.border.subtle.mix(theme.border.hairline, 0.72)
        };
        dl.quad_full(
            deck,
            QuadStyle {
                color_top: theme.translucent_overlay(0.95),
                color_bottom: theme.surface.elevated.with_alpha(0.96),
                radius: DECK_RADIUS,
                border_color: rim,
                border_width: 1.0,
                emissive: 0.0,
                hatch_period: 0.0,
            },
        );
        // Subtle top glass sheen + crisp left Jam accent rail.
        let sheen_alpha = if theme.is_light() { 0.35 } else { 0.06 };
        draw_glass_top_sheen(
            dl,
            deck,
            DECK_SHEEN_INSET_X,
            theme.text.primary.with_alpha(sheen_alpha),
        );
        dl.rounded(
            Rect::new(
                deck.x + 2.5,
                deck.y + DECK_RAIL_INSET_Y,
                DECK_RAIL_W,
                (deck.h - DECK_RAIL_INSET_Y * 2.0).max(8.0),
            ),
            theme.accent.jam,
            DECK_RAIL_W * 0.5,
        );

        let inner = deck.inset(DECK_INNER_PAD_X, DECK_INNER_PAD_Y);
        let piano_w = (inner.w * PIANO_W_RATIO).clamp(PIANO_MIN_W, PIANO_MAX_W);
        let right_w = (inner.w * RIG_W_RATIO).clamp(RIG_MIN_W, RIG_MAX_W);
        let mid_x = inner.x + piano_w + DECK_COL_GAP;
        let mid_w = (inner.right() - right_w - DECK_COL_GAP - mid_x).max(120.0);

        // 1. Left: 13-key chromatic piano (`C` .. `C+1`).
        draw_chromatic_piano(
            dl,
            Rect::new(inner.x, inner.y, piano_w, inner.h),
            jam,
            metrics,
            theme,
        );

        // 2. Center: Inline `[key]` SCALE & CHORD header + `1..8` Diatonic Scale-Degree Pads.
        draw_scale_degrees(
            dl,
            Rect::new(mid_x, inner.y, mid_w, inner.h),
            jam,
            metrics,
            theme,
        );

        // 3. Right: Poly Synth / Split Drum Kit target pill + Octave + Accent + Velocity.
        draw_jam_rig_and_modifiers(
            dl,
            Rect::new(inner.right() - right_w, inner.y, right_w, inner.h),
            jam,
            metrics,
            theme,
        );
    });
}

fn draw_chromatic_piano(
    dl: &mut DisplayList,
    rect: Rect,
    jam: &JamHudView,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    let scale = metrics.ui_scale;
    let base_midi = ((i16::from(jam.octave) + 1) * 12).clamp(0, 115) as u8;
    let white_w = ((rect.w - WHITE_KEY_GAP * 7.0) / 8.0).max(WHITE_KEY_MIN_W);
    let white_h = rect.h;
    let key_cap_h = (16.0 * scale).round();
    let note_lbl_h = (15.0 * scale).round();

    // Pass 1: 8 White keys (`C, D, E, F, G, A, B, C+1`).
    for (wi, &semi) in WHITE_SEMITONES.iter().enumerate() {
        let midi = base_midi.saturating_add(semi).min(127);
        let held = jam.held_midi_notes.contains(&midi);
        let is_root = semi == 0 || semi == 12;
        let wx = rect.x + wi as f32 * (white_w + WHITE_KEY_GAP);
        let kr = Rect::new(wx, rect.y, white_w, white_h);

        let (fill, border, glow) = if held {
            (
                theme.accent.jam,
                theme.focus_ring(theme.accent.jam),
                theme.glow.active_note,
            )
        } else if is_root {
            (
                theme.surface.key_root,
                theme.border.subtle.mix(theme.border.hairline, 0.65),
                0.0,
            )
        } else {
            (
                theme.surface.key_white,
                theme.border.subtle.mix(theme.border.hairline, 0.55),
                0.0,
            )
        };
        dl.panel(kr, fill, border, theme.radii.note + 1.0, 1.0, glow);

        let key_ch = CHROMATIC_JAM_KEYS[semi as usize].to_string();
        draw_mono_text_ui(
            dl,
            Rect::new(
                kr.x,
                kr.bottom() - key_cap_h - note_lbl_h - 3.0,
                kr.w,
                key_cap_h,
            ),
            &key_ch,
            metrics.font.small,
            true,
            if held {
                theme.text.inverted
            } else {
                theme.accent.jam
            },
            TextAlign::Center,
            metrics,
        );
        draw_mono_text_ui(
            dl,
            Rect::new(kr.x, kr.bottom() - note_lbl_h - 3.0, kr.w, note_lbl_h),
            &jam.white_key_labels[wi],
            metrics.font.micro,
            is_root,
            if held {
                theme.text.inverted
            } else {
                theme.text.muted
            },
            TextAlign::Center,
            metrics,
        );
    }

    // Pass 2: 5 Black keys (`C#, D#, F#, G#, A#`) strictly on top of white seams.
    let black_w = (white_w * BLACK_KEY_W_RATIO).max(BLACK_KEY_MIN_W);
    let black_h = (white_h * BLACK_KEY_H_RATIO).max((BLACK_KEY_MIN_H * scale).min(white_h * 0.62));
    for &(semi, left_wi) in &BLACK_SEMITONES {
        let midi = base_midi.saturating_add(semi).min(127);
        let held = jam.held_midi_notes.contains(&midi);
        let seam_x = rect.x
            + (left_wi as f32 + 1.0) * white_w
            + left_wi as f32 * WHITE_KEY_GAP
            + WHITE_KEY_GAP * 0.5;
        let bx = seam_x - black_w * 0.5;
        let br = Rect::new(bx, rect.y, black_w, black_h);

        let (fill, border, glow) = if held {
            (theme.accent.jam, theme.text.primary, theme.glow.active_note)
        } else {
            (theme.surface.key_black, theme.border.hairline, 0.0)
        };
        dl.panel(br, fill, border, theme.radii.note, 1.0, glow);

        let key_ch = CHROMATIC_JAM_KEYS[semi as usize].to_string();
        draw_mono_text_ui(
            dl,
            Rect::new(br.x, br.bottom() - key_cap_h - 4.0, br.w, key_cap_h),
            &key_ch,
            metrics.font.caption,
            true,
            if held {
                theme.text.inverted
            } else {
                theme.text.secondary
            },
            TextAlign::Center,
            metrics,
        );
    }
}

fn draw_scale_degrees(
    dl: &mut DisplayList,
    rect: Rect,
    jam: &JamHudView,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    let scale = metrics.ui_scale;
    let hdr_h = (DEGREE_HDR_H * scale).round();
    let keycap_h = (DEGREE_KEYCAP_H * scale).round();

    // Row 1: Clean SCALE + inline `[1..8]` hint and CHORD + inline `[/]` hint.
    let mut hx = rect.x;
    let font_cap = metrics.font.caption;
    let scale_name = clean_scale_name(&jam.scale_label);
    let scale_txt = format!("SCALE · {scale_name}");
    let scale_st = {
        let (bg, border, text_col) = theme.pill_colors(theme.badges.conductor, false);
        PillStyle {
            fill: bg,
            border: border.with_alpha(0.65),
            text_color: text_col,
            font_size: font_cap,
            bold: true,
            radius: theme.radii.pill,
            border_width: 1.0,
            emissive: 0.0,
            pad_x: RIG_PILL_PAD_X,
        }
    };
    let scale_tag_est = (metrics.text_width("1..8", font_cap) + 12.0).max(38.0 * scale);
    let max_scale_w = (rect.w * 0.50 - scale_tag_est - 6.0).max(64.0);
    let sw =
        measure_capsule_width_ui(&scale_txt, font_cap, RIG_PILL_PAD_X, metrics).min(max_scale_w);
    draw_pill_ui(
        dl,
        Rect::new(hx, rect.y, sw, hdr_h),
        &scale_txt,
        scale_st,
        metrics,
    );
    hx += sw + 5.0;
    let tag_y = rect.y + (hdr_h - keycap_h) * 0.5;
    let used_scale_key = draw_safe_tag_ui(
        dl,
        hx,
        tag_y,
        keycap_h,
        "1..8",
        false,
        theme.badges.conductor,
        metrics,
        theme,
    );
    hx += used_scale_key + 10.0;

    // CHORD voicing pill + inline `[/]` keycap hint.
    let chord_lbl = format!("CHORD · {}", chord_voicing_label(jam.chord_latch));
    let chord_active = jam.chord_latch != ChordVoicing::Single;
    let chord_st = if chord_active {
        let (bg, border, text_col) = theme.pill_colors(theme.accent.jam, true);
        PillStyle {
            fill: bg,
            border: border.with_alpha(0.80),
            text_color: text_col,
            font_size: font_cap,
            bold: true,
            radius: theme.radii.pill,
            border_width: 1.0,
            emissive: 0.0,
            pad_x: RIG_PILL_PAD_X,
        }
    } else {
        let mut st = PillStyle::subtle(theme);
        st.font_size = font_cap;
        st.pad_x = RIG_PILL_PAD_X;
        st
    };
    let slash_est = (24.0 * scale).round();
    let avail_chord_w = (rect.right() - hx - slash_est - 5.0).max(0.0);
    let cw =
        measure_capsule_width_ui(&chord_lbl, font_cap, RIG_PILL_PAD_X, metrics).min(avail_chord_w);
    if cw >= 62.0 {
        draw_pill_ui(
            dl,
            Rect::new(hx, rect.y, cw, hdr_h),
            &chord_lbl,
            chord_st,
            metrics,
        );
        hx += cw + 5.0;
        if hx + 18.0 <= rect.right() {
            let _ = draw_safe_tag_ui(
                dl,
                hx,
                tag_y,
                keycap_h,
                "/",
                chord_active,
                theme.accent.jam,
                metrics,
                theme,
            );
        }
    }

    // Row 2: 8 Glass Scale-Degree Pads (`1..8` + Roman numeral `I..VIII`).
    let pads_gap_y = (DEGREE_PADS_GAP_Y * scale).round();
    let pads_y = rect.y + hdr_h + pads_gap_y;
    let pads_h = (rect.bottom() - pads_y).max(36.0);
    let pad_w = ((rect.w - DEGREE_PAD_GAP_X * 7.0) / 8.0).max(22.0);
    let roman_h = (16.0 * scale).round();
    let pad_num_top = (8.0 * scale)
        .round()
        .min((pads_h - keycap_h - roman_h - 4.0).max(4.0));
    for (i, roman) in ROMAN_DEGREES.iter().enumerate() {
        let px = rect.x + i as f32 * (pad_w + DEGREE_PAD_GAP_X);
        let pr = Rect::new(px, pads_y, pad_w, pads_h);
        let is_tonic = i == 0 || i == 7;
        dl.quad_full(
            pr,
            QuadStyle {
                color_top: if is_tonic {
                    theme.tint_surface(theme.accent.jam, 0.36)
                } else {
                    theme.surface.key_scale
                },
                color_bottom: theme.surface.recessed,
                radius: DEGREE_PAD_RADIUS,
                border_color: if is_tonic {
                    theme.subtle_border(theme.accent.jam).with_alpha(0.65)
                } else {
                    theme.border.subtle.mix(theme.border.hairline, 0.55)
                },
                border_width: 1.0,
                emissive: 0.0,
                hatch_period: 0.0,
            },
        );
        if is_tonic {
            dl.rounded(
                Rect::new(pr.x + 6.0, pr.y + 2.0, (pr.w - 12.0).max(4.0), 2.0),
                theme.accent.jam,
                1.0,
            );
        }
        let num = (i + 1).to_string();
        let tw = (pad_w - 10.0).clamp(18.0, (26.0 * scale).round());
        let _ = draw_safe_tag_ui(
            dl,
            pr.x + (pr.w - tw) * 0.5,
            pr.y + pad_num_top,
            keycap_h,
            &num,
            is_tonic,
            theme.accent.jam,
            metrics,
            theme,
        );
        draw_mono_text_ui(
            dl,
            Rect::new(pr.x, pr.bottom() - roman_h - 6.0, pr.w, roman_h),
            roman,
            metrics.font.small,
            true,
            if is_tonic {
                theme.text.primary
            } else {
                theme.text.secondary
            },
            TextAlign::Center,
            metrics,
        );
    }
}

fn draw_jam_rig_and_modifiers(
    dl: &mut DisplayList,
    rect: Rect,
    jam: &JamHudView,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    let scale = metrics.ui_scale;
    let row1_h = (RIG_ROW1_H * scale).round();
    let row2_h = (RIG_ROW2_H * scale).round();
    let vel_row_h = (18.0 * scale).round();
    let row_gap = (RIG_ROW_GAP * scale)
        .round()
        .min(((rect.h - row1_h - row2_h - vel_row_h) * 0.5).max(3.0));
    let tab_h = (22.0 * scale).round().min(row1_h);

    // Row 1: Target Rig / Split Drum Kit pill + `[Tab]` keycap.
    let tab_est_w = (metrics.text_width("Tab", metrics.font.caption) + 12.0).max(36.0 * scale);
    let tab_x = rect.right() - tab_est_w;
    let tab_w = draw_safe_tag_ui(
        dl,
        tab_x,
        rect.y + (row1_h - tab_h) * 0.5,
        tab_h,
        "Tab",
        false,
        theme.accent.jam,
        metrics,
        theme,
    );
    let rig_rect = Rect::new(rect.x, rect.y, (rect.w - tab_w - 8.0).max(60.0), row1_h);

    let is_kit = jam.target_node.is_some() && jam.target_is_split;
    let (rig_icon, rig_kind_tag, rig_accent) = if jam.target_node.is_none() {
        (IconId::Warning, "NONE", theme.badges.warning)
    } else if is_kit {
        (IconId::Grid, "KIT", theme.accent.routing)
    } else {
        (IconId::Play, "RIG", theme.accent.jam)
    };
    let (bg, border, _) = theme.pill_colors(rig_accent, true);
    dl.panel(
        rig_rect,
        bg,
        border.with_alpha(0.75),
        theme.radii.pill,
        1.0,
        0.0,
    );

    let icon_sz = (RIG_ICON_SIZE * scale).round();
    let icon_rect = Rect::new(
        rig_rect.x + RIG_PILL_PAD_X,
        rig_rect.y + (rig_rect.h - icon_sz) * 0.5,
        icon_sz,
        icon_sz,
    );
    dl.icon(icon_rect, rig_icon, rig_accent, 0.0, 0.0);

    let kind_w = (metrics.text_width(rig_kind_tag, metrics.font.caption) + 10.0).ceil();
    let kind_rect = Rect::new(
        icon_rect.right() + 6.0,
        rig_rect.y + 5.0,
        kind_w,
        (rig_rect.h - 10.0).max(12.0),
    );
    dl.rounded(kind_rect, rig_accent.with_alpha(0.22), 3.0);
    dl.text(
        kind_rect,
        rig_kind_tag,
        metrics.font.caption,
        true,
        rig_accent,
        TextAlign::Center,
    );

    let name_x = kind_rect.right() + 7.0;
    draw_mono_text_ui(
        dl,
        Rect::new(
            name_x,
            rig_rect.y,
            (rig_rect.right() - RIG_PILL_PAD_X - name_x).max(16.0),
            rig_rect.h,
        ),
        &jam.target_name,
        metrics.font.small,
        true,
        theme.text.primary,
        TextAlign::Left,
        metrics,
    );

    // Row 2: Octave, Accent Latch, and Live Record pills.
    let row2_y = rect.y + row1_h + row_gap;
    let mut x = rect.x;
    let font_cap = metrics.font.caption;

    let oct_lbl = format!("OCT C{} </>", jam.octave);
    let mut oct_st = PillStyle::subtle(theme);
    oct_st.font_size = font_cap;
    oct_st.pad_x = RIG_PILL_PAD_X;
    let ow = measure_capsule_width_ui(&oct_lbl, font_cap, RIG_PILL_PAD_X, metrics);
    draw_pill_ui(
        dl,
        Rect::new(x, row2_y, ow, row2_h),
        &oct_lbl,
        oct_st,
        metrics,
    );
    x += ow + 6.0;

    let acc_lbl = if jam.accent_latch {
        "ACCENT ON [']"
    } else {
        "ACCENT [']"
    };
    let acc_st = if jam.accent_latch {
        let (a_bg, a_br, a_tx) = theme.pill_colors(theme.accent.edit, true);
        PillStyle {
            fill: a_bg,
            border: a_br.with_alpha(0.85),
            text_color: a_tx,
            font_size: font_cap,
            bold: true,
            radius: theme.radii.pill,
            border_width: 1.0,
            emissive: 0.0,
            pad_x: RIG_PILL_PAD_X,
        }
    } else {
        let mut st = PillStyle::subtle(theme);
        st.font_size = font_cap;
        st.pad_x = RIG_PILL_PAD_X;
        st
    };
    let aw = measure_capsule_width_ui(acc_lbl, font_cap, RIG_PILL_PAD_X, metrics);
    if x + aw <= rect.right() {
        draw_pill_ui(
            dl,
            Rect::new(x, row2_y, aw, row2_h),
            acc_lbl,
            acc_st,
            metrics,
        );
        x += aw + 6.0;
    }

    if jam.record_armed {
        let mut rec_st = PillStyle::solid_accent(theme.accent.alert, theme.glow.clip * 0.45, theme);
        rec_st.font_size = font_cap;
        rec_st.pad_x = RIG_PILL_PAD_X;
        let rw = measure_capsule_width_ui("● REC", font_cap, RIG_PILL_PAD_X, metrics);
        if x + rw <= rect.right() {
            draw_pill_ui(
                dl,
                Rect::new(x, row2_y, rw, row2_h),
                "● REC",
                rec_st,
                metrics,
            );
        }
    }

    // Row 3: Base Velocity normalized gauge (`10%..100%`).
    let row3_y = row2_y + row2_h + row_gap + 2.0;
    let vel_pct = (jam.base_velocity * 100.0).round() as u32;
    let eff_vel = if jam.accent_latch {
        1.0
    } else {
        jam.base_velocity
    };
    let vel_lbl = format!("VEL {vel_pct}% [-/=]");
    let lbl_w = (metrics.text_width(&vel_lbl, metrics.font.caption) + 6.0)
        .clamp(92.0 * scale, (rect.w * 0.54).max(92.0 * scale));
    draw_mono_text_ui(
        dl,
        Rect::new(rect.x, row3_y, lbl_w, vel_row_h),
        &vel_lbl,
        metrics.font.caption,
        true,
        theme.text.secondary,
        TextAlign::Left,
        metrics,
    );
    draw_norm_gauge(
        dl,
        Rect::new(
            rect.x + lbl_w + 8.0,
            row3_y + (vel_row_h - VEL_GAUGE_H) * 0.5,
            (rect.w - lbl_w - 8.0).max(32.0),
            VEL_GAUGE_H,
        ),
        NormGaugeSpec {
            base_norm: jam.base_velocity,
            effective_norm: eff_vel,
            default_norm: Some(VEL_DEFAULT_NORM),
            bipolar: false,
            accent: theme.accent.jam,
            emissive: if jam.accent_latch {
                theme.glow.active_note * 0.5
            } else {
                0.0
            },
        },
        theme,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::prelude::NodeId;
    use std::num::NonZeroU64;

    #[test]
    fn clean_scale_name_extracts_scale_without_duplicating_chord_hint() {
        assert_eq!(clean_scale_name("C4 Minor [1..8] · [/] Triad"), "C4 Minor");
        assert_eq!(clean_scale_name("D4 Dorian [1..8]"), "D4 Dorian");
        assert_eq!(clean_scale_name("F#3 Phrygian"), "F#3 Phrygian");
    }

    #[test]
    fn jam_hud_renders_split_drum_kit_and_inline_hints_cleanly_in_both_themes() {
        let jam = JamHudView {
            target_node: Some(NodeId(NonZeroU64::new(4).unwrap())),
            target_name: "808 Drum Kit".into(),
            target_is_split: true,
            octave: 3,
            base_velocity: 0.85,
            accent_latch: true,
            chord_latch: ChordVoicing::Triad,
            scale_label: "C4 Minor [1..8] · [/] Triad".into(),
            white_key_labels: [
                "C3".into(),
                "D3".into(),
                "E3".into(),
                "F3".into(),
                "G3".into(),
                "A3".into(),
                "B3".into(),
                "C4".into(),
            ],
            held_midi_notes: vec![48, 52, 55],
            record_armed: true,
        };
        assert!(jam.target_is_split);

        for theme in [Theme::cadence_dark(), Theme::studio_light()] {
            let mut dl = DisplayList::new(1440.0, 900.0, 1.0);
            let ui = UiMetrics::for_family(
                dl.viewport,
                1.0,
                cadence_app::view::prelude::FontFamily::default(),
            );
            draw_jam_hud(
                &mut dl,
                Rect::new(0.0, 900.0 - JAM_HUD_H - 28.0, 1440.0, JAM_HUD_H),
                &jam,
                &ui,
                &theme,
            );
            assert_eq!(dl.clip_depth(), 1);
            assert!(!dl.base.quads.is_empty());
            assert!(!dl.base.glyphs.is_empty());
        }
    }
}
