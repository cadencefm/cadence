//! Bottom translucent Jam Performance HUD (`JamHudView`): 13-key chromatic piano
//! (`z..m,`), `1..8` diatonic scale-degree pads, octave, velocity, `Accent`, and target rig.

use crate::display::{DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use crate::widgets::primitives::{
    draw_card_frame, draw_mono_text, draw_norm_gauge, draw_pill, draw_safe_tag, measure_pill_width,
    CardFrameSpec, NormGaugeSpec, PillStyle,
};
use cadence_app::view::JamHudView;
use cadence_app::CHROMATIC_JAM_KEYS;
use cadence_core::graph::ChordVoicing;
use cadence_core::music::note_name;

pub const JAM_HUD_H: f32 = 136.0;

const WHITE_SEMITONES: [u8; 8] = [0, 2, 4, 5, 7, 9, 11, 12];
/// `(semitone_offset, preceding_white_key_index)`
const BLACK_SEMITONES: [(u8, usize); 5] = [(1, 0), (3, 1), (6, 3), (8, 4), (10, 5)];
const ROMAN_DEGREES: [&str; 8] = ["I", "II", "III", "IV", "V", "VI", "VII", "VIII"];

fn chord_voicing_label(v: ChordVoicing) -> &'static str {
    match v {
        ChordVoicing::Single => "Single",
        ChordVoicing::Fifth => "Power 5th",
        ChordVoicing::Triad => "Triad",
        ChordVoicing::TriadInv1 => "Triad 1st",
        ChordVoicing::TriadInv2 => "Triad 2nd",
        ChordVoicing::Seventh => "7th Chord",
        ChordVoicing::Ninth => "9th Chord",
        ChordVoicing::Spread => "Spread",
    }
}

/// Render the docked bottom translucent Jam Performance HUD.
pub fn draw_jam_hud(dl: &mut DisplayList, rect: Rect, jam: &JamHudView, theme: &Theme) {
    if rect.is_empty() {
        return;
    }
    dl.with_clip(rect, |dl| {
        let pad = rect.inset(8.0, 4.0);
        draw_card_frame(
            dl,
            pad,
            CardFrameSpec {
                fill_top: theme.translucent_overlay(0.94),
                fill_bottom: theme.dimmed(theme.surface.recessed, 0.96),
                border: theme.accent.jam,
                border_width: 1.5,
                radius: theme.radii.panel,
                emissive: theme.glow.jam_border * 0.75,
                left_rail: Some(theme.accent.jam),
                top_rail: None,
            },
            theme,
        );

        let inner = pad.inset(14.0, 10.0);
        let piano_w = (inner.w * 0.34).clamp(240.0, 400.0);
        let right_w = (inner.w * 0.31).clamp(220.0, 380.0);
        let mid_x = inner.x + piano_w + 18.0;
        let mid_w = (inner.right() - right_w - 18.0 - mid_x).max(120.0);

        // 1. Left: 13-key chromatic piano (`C` .. `C+1`).
        let piano_rect = Rect::new(inner.x, inner.y, piano_w, inner.h);
        draw_chromatic_piano(dl, piano_rect, jam, theme);

        // 2. Center: Scale header + Chord Latch + `1..8` Diatonic Scale-Degree Pads.
        let deg_rect = Rect::new(mid_x, inner.y, mid_w, inner.h);
        draw_scale_degrees(dl, deg_rect, jam, theme);

        // 3. Right: Target Synth Rig + Octave + Velocity + Accent + Record badges.
        let rig_rect = Rect::new(inner.right() - right_w, inner.y, right_w, inner.h);
        draw_jam_rig_and_modifiers(dl, rig_rect, jam, theme);
    });
}

fn draw_chromatic_piano(dl: &mut DisplayList, rect: Rect, jam: &JamHudView, theme: &Theme) {
    let base_midi = ((i16::from(jam.octave) + 1) * 12).clamp(0, 115) as u8;
    let gap = 2.0;
    let white_w = ((rect.w - gap * 7.0) / 8.0).max(18.0);
    let white_h = rect.h;

    // Painter's pass 1: 8 White keys (`C, D, E, F, G, A, B, C+1`).
    for (wi, &semi) in WHITE_SEMITONES.iter().enumerate() {
        let midi = base_midi.saturating_add(semi).min(127);
        let held = jam.held_midi_notes.contains(&midi);
        let is_root = semi == 0 || semi == 12;
        let wx = rect.x + wi as f32 * (white_w + gap);
        let kr = Rect::new(wx, rect.y, white_w, white_h);

        let (fill, border, glow) = if held {
            (
                theme.accent.jam,
                theme.focus_ring(theme.accent.jam),
                theme.glow.active_note,
            )
        } else if is_root {
            (theme.surface.key_root, theme.border.hairline, 0.0)
        } else {
            (theme.surface.key_white, theme.border.hairline, 0.0)
        };
        dl.panel(kr, fill, border, theme.radii.note, 1.0, glow);

        let key_ch = CHROMATIC_JAM_KEYS[semi as usize].to_string();
        draw_mono_text(
            dl,
            Rect::new(kr.x, kr.bottom() - 34.0, kr.w, 16.0),
            &key_ch,
            theme.font.small,
            true,
            if held {
                theme.text.inverted
            } else {
                theme.accent.jam
            },
            TextAlign::Center,
            theme,
        );
        draw_mono_text(
            dl,
            Rect::new(kr.x, kr.bottom() - 18.0, kr.w, 15.0),
            &note_name(midi),
            10.0,
            is_root,
            if held {
                theme.text.inverted
            } else {
                theme.text.muted
            },
            TextAlign::Center,
            theme,
        );
    }

    // Painter's pass 2: 5 Black keys (`C#, D#, F#, G#, A#`) on top of white key seams.
    let black_w = (white_w * 0.64).max(14.0);
    let black_h = (white_h * 0.58).max(40.0);
    for &(semi, left_wi) in &BLACK_SEMITONES {
        let midi = base_midi.saturating_add(semi).min(127);
        let held = jam.held_midi_notes.contains(&midi);
        let seam_x = rect.x + (left_wi as f32 + 1.0) * white_w + left_wi as f32 * gap + gap * 0.5;
        let bx = seam_x - black_w * 0.5;
        let br = Rect::new(bx, rect.y, black_w, black_h);

        let (fill, border, glow) = if held {
            (theme.accent.jam, theme.text.primary, theme.glow.active_note)
        } else {
            (theme.surface.key_black, theme.border.hairline, 0.0)
        };
        dl.panel(br, fill, border, theme.radii.note, 1.0, glow);

        let key_ch = CHROMATIC_JAM_KEYS[semi as usize].to_string();
        draw_mono_text(
            dl,
            Rect::new(br.x, br.bottom() - 20.0, br.w, 16.0),
            &key_ch,
            10.5,
            true,
            if held {
                theme.text.inverted
            } else {
                theme.text.secondary
            },
            TextAlign::Center,
            theme,
        );
    }
}

fn draw_scale_degrees(dl: &mut DisplayList, rect: Rect, jam: &JamHudView, theme: &Theme) {
    let hdr_h = 24.0;
    let scale_txt = format!("SCALE · {}", jam.scale_label);
    let scale_st = PillStyle::badge(theme.badges.conductor, theme);
    let sw = measure_pill_width(&scale_txt, scale_st, theme).min(rect.w * 0.58);
    draw_pill(
        dl,
        Rect::new(rect.x, rect.y, sw, hdr_h),
        &scale_txt,
        scale_st,
        theme,
    );

    let chord_lbl = format!("CHORD · {}", chord_voicing_label(jam.chord_latch));
    let chord_active = jam.chord_latch != ChordVoicing::Single;
    let chord_st = if chord_active {
        PillStyle::badge(theme.accent.jam, theme)
    } else {
        PillStyle::subtle(theme)
    };
    let cw = measure_pill_width(&chord_lbl, chord_st, theme).min((rect.w - sw - 8.0).max(0.0));
    if cw >= 64.0 {
        draw_pill(
            dl,
            Rect::new(rect.x + sw + 8.0, rect.y, cw, hdr_h),
            &chord_lbl,
            chord_st,
            theme,
        );
    }

    // 8 Scale-Degree Pads (`1..8`).
    let pads_y = rect.y + hdr_h + 12.0;
    let pads_h = (rect.bottom() - pads_y).max(36.0);
    let gap = 5.0;
    let pad_w = ((rect.w - gap * 7.0) / 8.0).max(22.0);
    for (i, roman) in ROMAN_DEGREES.iter().enumerate() {
        let px = rect.x + i as f32 * (pad_w + gap);
        let pr = Rect::new(px, pads_y, pad_w, pads_h);
        let is_tonic = i == 0 || i == 7;
        draw_card_frame(
            dl,
            pr,
            CardFrameSpec {
                fill_top: if is_tonic {
                    theme.surface.key_root
                } else {
                    theme.surface.key_scale
                },
                fill_bottom: theme.surface.recessed,
                border: if is_tonic {
                    theme.subtle_border(theme.accent.jam)
                } else {
                    theme.border.hairline
                },
                border_width: 1.0,
                radius: theme.radii.pill,
                emissive: 0.0,
                left_rail: None,
                top_rail: is_tonic.then_some(theme.accent.jam),
            },
            theme,
        );
        let num = (i + 1).to_string();
        let tag_h = 18.0;
        let tw = (pad_w - 10.0).clamp(18.0, 26.0);
        let _ = draw_safe_tag(
            dl,
            pr.x + (pr.w - tw) * 0.5,
            pr.y + 8.0,
            tag_h,
            &num,
            is_tonic,
            theme.accent.jam,
            theme,
        );
        draw_mono_text(
            dl,
            Rect::new(pr.x, pr.bottom() - 24.0, pr.w, 18.0),
            roman,
            theme.font.small,
            true,
            theme.text.secondary,
            TextAlign::Center,
            theme,
        );
    }
}

fn draw_jam_rig_and_modifiers(dl: &mut DisplayList, rect: Rect, jam: &JamHudView, theme: &Theme) {
    // Row 1: Target Synth/Kit Rig pill + `[Tab]` hint.
    let row1_h = 28.0;
    let rig_txt = format!("▸ RIG · {}", jam.target_name);
    let rig_st = if jam.target_node.is_some() {
        PillStyle::active_tab(theme.accent.jam, theme)
    } else {
        PillStyle::badge(theme.badges.warning, theme)
    };
    let tab_w = draw_safe_tag(
        dl,
        rect.right() - 42.0,
        rect.y + 3.0,
        22.0,
        "Tab",
        false,
        theme.accent.jam,
        theme,
    );
    draw_pill(
        dl,
        Rect::new(rect.x, rect.y, (rect.w - tab_w - 8.0).max(60.0), row1_h),
        &rig_txt,
        rig_st,
        theme,
    );

    // Row 2: Octave, Accent Latch, and Live Record status pills.
    let row2_y = rect.y + row1_h + 10.0;
    let row2_h = 26.0;
    let mut x = rect.x;
    let oct_lbl = format!("OCT C{} </>", jam.octave);
    let oct_st = PillStyle::subtle(theme);
    let ow = measure_pill_width(&oct_lbl, oct_st, theme);
    draw_pill(
        dl,
        Rect::new(x, row2_y, ow, row2_h),
        &oct_lbl,
        oct_st,
        theme,
    );
    x += ow + 6.0;

    let acc_lbl = if jam.accent_latch {
        "ACCENT ON [']"
    } else {
        "ACCENT [']"
    };
    let acc_st = if jam.accent_latch {
        PillStyle::solid_accent(theme.accent.edit, theme.glow.edit_border * 0.5, theme)
    } else {
        PillStyle::subtle(theme)
    };
    let aw = measure_pill_width(acc_lbl, acc_st, theme);
    if x + aw <= rect.right() {
        draw_pill(dl, Rect::new(x, row2_y, aw, row2_h), acc_lbl, acc_st, theme);
        x += aw + 6.0;
    }

    if jam.record_armed {
        let rec_st = PillStyle::solid_accent(theme.accent.alert, theme.glow.clip * 0.5, theme);
        let rw = measure_pill_width("● REC", rec_st, theme);
        if x + rw <= rect.right() {
            draw_pill(dl, Rect::new(x, row2_y, rw, row2_h), "● REC", rec_st, theme);
        }
    }

    // Row 3: Base Velocity normalized gauge (`10%..100%`).
    let row3_y = row2_y + row2_h + 12.0;
    let vel_pct = (jam.base_velocity * 100.0).round() as u32;
    let eff_vel = if jam.accent_latch {
        1.0
    } else {
        jam.base_velocity
    };
    let vel_lbl = format!("VEL {vel_pct}% [-/=]");
    let lbl_w = 112.0_f32.min(rect.w * 0.48);
    draw_mono_text(
        dl,
        Rect::new(rect.x, row3_y, lbl_w, 20.0),
        &vel_lbl,
        theme.font.small,
        true,
        theme.text.secondary,
        TextAlign::Left,
        theme,
    );
    draw_norm_gauge(
        dl,
        Rect::new(
            rect.x + lbl_w + 8.0,
            row3_y + 5.0,
            (rect.w - lbl_w - 8.0).max(32.0),
            10.0,
        ),
        NormGaugeSpec {
            base_norm: jam.base_velocity,
            effective_norm: eff_vel,
            default_norm: Some(0.80),
            bipolar: false,
            accent: theme.accent.jam,
            emissive: if jam.accent_latch {
                theme.glow.active_note * 0.6
            } else {
                0.0
            },
        },
        theme,
    );
}
