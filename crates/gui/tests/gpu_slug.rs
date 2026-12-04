//! Headless Metal/`wgpu` verification suite for textureless `Slug` GPU vector text,
//! `IconId` vector micro-icons, single-pass painter's-order occlusion, rotated/zoomed
//! antialiasing, zero-allocation continuous zoom, and Dark/Light stem compensation.

use cadence_gui::display::{DisplayList, DrawCmd, Rect, TextAlign};
use cadence_gui::font::global_slug_atlas;
use cadence_gui::headless::{distinct_pixel_ratio, save_rgba8_png, HeadlessGpu};
use cadence_gui::hit::{HitShape, HitTarget};
use cadence_gui::icon::IconId;
use cadence_gui::metrics::UiMetrics;
use cadence_gui::theme::{Color, Theme};
use std::path::PathBuf;

fn px_rgb(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 3] {
    let idx = ((y * width + x) * 4) as usize;
    [rgba[idx], rgba[idx + 1], rgba[idx + 2]]
}

fn rgb_dist(a: [u8; 3], b: [u8; 3]) -> i32 {
    (i32::from(a[0]) - i32::from(b[0])).abs()
        + (i32::from(a[1]) - i32::from(b[1])).abs()
        + (i32::from(a[2]) - i32::from(b[2])).abs()
}

#[test]
fn headless_metal_slug_interleaved_occlusion_rotation_aa_and_zero_alloc_zoom() {
    let width = 640u32;
    let height = 420u32;
    let mut gpu = HeadlessGpu::new(width, height).expect("initialize headless Metal GPU");
    let theme = Theme::cadence_dark();
    let mut dl = DisplayList::new(width as f32, height as f32, 1.0);

    // 1. Overlapping cards inside the SAME `base` layer:
    //    Card A (blue) + bright white text "WWWWWWWWWW" drawn FIRST,
    //    followed immediately by opaque Card B (dark slate) overlapping the right half of Card A's text!
    let card_a_rect = Rect::new(24.0, 24.0, 320.0, 120.0);
    let card_b_rect = Rect::new(170.0, 24.0, 200.0, 120.0);
    let card_a_fill = theme.surface.selection;
    let card_b_fill = theme.surface.elevated;
    let text_col = theme.text.primary;

    dl.fill(dl.viewport, theme.surface.canvas);
    dl.fill(card_a_rect, card_a_fill);
    dl.text(
        Rect::new(34.0, 48.0, 300.0, 72.0),
        "WWWWWWWWWWWW",
        30.0,
        true,
        text_col,
        TextAlign::Left,
    );
    // Opaque Card B drawn strictly AFTER Card A's text inside the SAME `base` layer!
    dl.fill(card_b_rect, card_b_fill);

    // 2. Rotated 35-degree label on top of Card B's right-adjacent canvas area.
    let rot_rect = Rect::new(390.0, 24.0, 226.0, 180.0);
    dl.fill(rot_rect, theme.surface.recessed);
    let angle_35 = 35.0_f32.to_radians();
    dl.text_transformed(
        [503.0, 114.0],
        "ORBIT 35°",
        22.0,
        true,
        theme.accent.focus,
        TextAlign::Center,
        angle_35,
        0.0,
    );

    // 3. Scaled Hero text at 0.45x and 1.75x + compound hole '0' & IconId::Coda.
    let zoom_rect = Rect::new(24.0, 168.0, 346.0, 220.0);
    dl.fill(zoom_rect, theme.surface.recessed);
    dl.text_transformed(
        [44.0, 205.0],
        "HERO 0.45x -/= -> </>",
        24.0 * 0.45,
        true,
        theme.text.primary,
        TextAlign::Left,
        0.0,
        0.0,
    );
    dl.text_transformed(
        [44.0, 275.0],
        "HERO 1.75x",
        24.0 * 1.75,
        true,
        theme.accent.edit,
        TextAlign::Left,
        0.0,
        0.35,
    );
    dl.icon(
        Rect::new(44.0, 316.0, 56.0, 56.0),
        IconId::Coda,
        theme.accent.focus,
        0.0,
        0.0,
    );
    dl.icon(
        Rect::new(116.0, 316.0, 56.0, 56.0),
        IconId::Segno,
        theme.accent.modulation,
        0.0,
        0.0,
    );

    // Verify DrawCmd::Glyphs interleaving directly in base.commands:
    // Quads(bg + Card A) -> Glyphs(Card A text) -> Quads(Card B + rot bg) -> Glyphs(rot) -> ...
    let cmd_kinds: Vec<u8> = dl
        .base
        .commands
        .iter()
        .map(|c| match c {
            DrawCmd::Quads(_) => 0,
            DrawCmd::Curves(_) => 1,
            DrawCmd::Glyphs(_) => 2,
        })
        .collect();
    assert!(
        cmd_kinds.windows(3).any(|w| w == [0, 2, 0]),
        "expected Quads -> Glyphs -> Quads single-pass painter interleaving, got {cmd_kinds:?}"
    );
    assert!(dl.first_missing_glyph().is_none());

    let rgba = gpu
        .render_display_list_rgba8(&dl, &theme)
        .expect("render interleaved Slug DisplayList");

    // Assertion 1: ZERO Card A text pixels bleed through Card B's opaque interior!
    let expected_b = [card_b_fill.r, card_b_fill.g, card_b_fill.b];
    let mut bleed_pixels = 0usize;
    for y in 48..120 {
        for x in 182..355 {
            let p = px_rgb(&rgba, width, x, y);
            if rgb_dist(p, expected_b) > 6 {
                bleed_pixels += 1;
            }
        }
    }
    assert_eq!(
        bleed_pixels, 0,
        "Card A text bled through opaque Card B ({bleed_pixels} non-Card-B pixels)"
    );

    // Verify Card A text IS visibly rendered on the unoccluded left portion [34..160, 48..120].
    let expected_a = [card_a_fill.r, card_a_fill.g, card_a_fill.b];
    let mut card_a_ink = 0usize;
    for y in 48..120 {
        for x in 34..160 {
            if rgb_dist(px_rgb(&rgba, width, x, y), expected_a) > 40 {
                card_a_ink += 1;
            }
        }
    }
    assert!(
        card_a_ink > 200,
        "Card A visible text must render crisp ink pixels (got {card_a_ink})"
    );

    // Assertion 2: Rotated 35-degree label exhibits BOTH solid stem ink AND smooth intermediate AA pixels!
    let bg_rot = [
        theme.surface.recessed.r,
        theme.surface.recessed.g,
        theme.surface.recessed.b,
    ];
    let fg_rot = [
        theme.accent.focus.r,
        theme.accent.focus.g,
        theme.accent.focus.b,
    ];
    let mut rot_solid = 0usize;
    let mut rot_aa = 0usize;
    for y in 34..194 {
        for x in 400..606 {
            let p = px_rgb(&rgba, width, x, y);
            let d_bg = rgb_dist(p, bg_rot);
            let d_fg = rgb_dist(p, fg_rot);
            if d_fg <= 18 {
                rot_solid += 1;
            } else if d_bg > 15 && d_fg > 18 {
                rot_aa += 1;
            }
        }
    }
    assert!(
        rot_solid > 80 && rot_aa > 80,
        "rotated 35° Slug text must have solid cores ({rot_solid}) and smooth AA fringes ({rot_aa})"
    );

    // Assertion 3: Zero GPU buffer allocations/resizes across 600 continuous-zoom frames (0.45x <-> 1.75x)!
    let allocs_after_warmup = gpu.gpu_alloc_count();
    for frame in 0..600u32 {
        let t = frame as f32 / 599.0;
        let zoom = 0.45 + (1.75 - 0.45) * (0.5 - 0.5 * (t * std::f32::consts::TAU).cos());
        let angle = (t - 0.5) * 0.9;
        dl.clear();
        dl.fill(dl.viewport, theme.surface.canvas);
        dl.panel(
            Rect::new(40.0, 40.0, 560.0, 340.0),
            theme.surface.elevated,
            theme.accent.focus,
            6.0,
            1.0,
            0.25,
        );
        dl.text_transformed(
            [320.0, 170.0],
            "CADENCE SLUG 0.45x..1.75x",
            22.0 * zoom,
            true,
            theme.text.primary,
            TextAlign::Center,
            angle,
            0.2,
        );
        dl.text(
            Rect::new(60.0, 280.0, 520.0, 40.0),
            format!("Frame {frame:03} · Zoom {zoom:.2}x · 126.0 BPM · -6.4 dB"),
            13.0 * zoom.clamp(0.7, 1.3),
            false,
            theme.text.secondary,
            TextAlign::Center,
        );
        dl.icon(
            Rect::new(
                296.0,
                326.0,
                32.0 * zoom.clamp(0.6, 1.4),
                32.0 * zoom.clamp(0.6, 1.4),
            ),
            IconId::Vamp,
            theme.accent.playhead,
            angle,
            0.3,
        );
        // Submit render directly without readback stall on intermediate frames.
        gpu.render_display_list_rgba8(&dl, &theme)
            .expect("zoom frame render succeeded");
    }
    assert_eq!(
        gpu.gpu_alloc_count(),
        allocs_after_warmup,
        "600 continuous-zoom Slug frames must perform ZERO GPU buffer reallocations"
    );
}

#[test]
fn headless_metal_slug_on_demand_unicode_uploads_incrementally() {
    let mut gpu = HeadlessGpu::new(320, 120).expect("initialize headless Metal GPU");
    let theme = Theme::cadence_dark();
    let mut dl = DisplayList::new(320.0, 120.0, 1.0);

    // Warmup frame before compiling unseen Unicode characters.
    dl.fill(dl.viewport, theme.surface.canvas);
    dl.text(
        Rect::new(16.0, 20.0, 280.0, 40.0),
        "Warmup",
        24.0,
        false,
        theme.text.primary,
        TextAlign::Left,
    );
    let _ = gpu.render_display_list_rgba8(&dl, &theme).unwrap();

    // Now render Latin-extended & Greek glyphs not in ASCII or PRECOMPILED_SYMBOLS (`Ø`, `λ`, `Ω`, `é`, `ñ`).
    dl.clear();
    dl.fill(dl.viewport, theme.surface.canvas);
    dl.text(
        Rect::new(16.0, 20.0, 280.0, 80.0),
        "Ø λ Ω é ñ",
        32.0,
        false,
        theme.text.primary,
        TextAlign::Left,
    );
    assert!(
        dl.first_missing_glyph().is_none(),
        "JetBrains Mono covers Ø λ Ω é ñ natively via on-demand compilation"
    );
    let rgba = gpu.render_display_list_rgba8(&dl, &theme).unwrap();
    let ratio = distinct_pixel_ratio(&rgba, theme.surface.canvas);
    assert!(
        ratio > 0.02,
        "on-demand Unicode glyphs must upload and render visibly (ratio={ratio:.4})"
    );
}

fn build_slug_showcase_display_list(
    logical_w: f32,
    logical_h: f32,
    scale: f32,
    theme: &Theme,
) -> DisplayList {
    let mut dl = DisplayList::new(logical_w, logical_h, scale);
    let fm = global_slug_atlas().metrics(false);
    let ui = UiMetrics::for_viewport(dl.viewport, 1.0, fm);

    dl.fill(dl.viewport, theme.surface.canvas);

    // Header band
    let header = Rect::new(20.0, 16.0, logical_w - 40.0, 44.0);
    dl.panel(
        header,
        theme.surface.header,
        theme.border.focused,
        theme.radii.panel,
        1.0,
        theme.glow.focus_border,
    );
    dl.text(
        Rect::new(header.x + 14.0, header.y, 440.0, header.h),
        format!(
            "CADENCE SLUG GPU TYPOGRAPHY · {} ({:.0}x DPI)",
            theme.name, scale
        ),
        ui.font.title,
        true,
        theme.text.primary,
        TextAlign::Left,
    );
    dl.text(
        Rect::new(header.right() - 360.0, header.y, 346.0, header.h),
        format!(
            "upem={} · adv={:.3}em · cap={:.3}em",
            fm.units_per_em, fm.advance_em, fm.cap_height_em
        ),
        ui.font.small,
        false,
        theme.text.secondary,
        TextAlign::Right,
    );

    // Left column: FontTokens ramp + ligature immunity + compound holes + occlusion proof
    let left_panel = Rect::new(20.0, 74.0, 560.0, 320.0);
    dl.panel(
        left_panel,
        theme.surface.elevated,
        theme.border.hairline,
        theme.radii.panel,
        1.0,
        0.0,
    );
    dl.push_hit(HitTarget::LensStage, HitShape::Rect(left_panel));

    let samples: [(&str, f32, bool, Color); 7] = [
        (
            "TITLE 13.5px Bold  · 0123456789 @ B 8 Q g",
            ui.font.title,
            true,
            theme.text.primary,
        ),
        (
            "BODY  13.0px Reg   · Acid Ladder LP · 1.45 kHz",
            ui.font.body,
            false,
            theme.text.primary,
        ),
        (
            "SMALL 11.5px Bold  · -/= != -> => <= >= </> ...",
            ui.font.small,
            true,
            theme.accent.focus,
        ),
        (
            "CAPT  10.5px Reg   · ·→↪›▸●▏⌥✓–—…←↓−≤≥■□▲▶▼◀◆◇◈◉♭♯°±Δ∥",
            ui.font.caption,
            false,
            theme.text.secondary,
        ),
        (
            "MICRO  9.5px Reg   · -18.4 dB · +3st · D.S. al Coda · 960 PPQ",
            ui.font.micro,
            false,
            theme.text.muted,
        ),
        (
            "ZOOM 0.45x (9.9px) · Sharp sub-10px stems without bitmap blur",
            22.0 * 0.45,
            false,
            theme.text.primary,
        ),
        (
            "ZOOM 1.75x · Crisp vector",
            18.0 * 1.75,
            true,
            theme.accent.edit,
        ),
    ];

    let mut y = left_panel.y + 12.0;
    for (label, sz, bold, col) in samples {
        let row_h = (sz * 1.45).max(24.0);
        dl.text(
            Rect::new(left_panel.x + 14.0, y, left_panel.w - 28.0, row_h),
            label,
            sz,
            bold,
            col,
            TextAlign::Left,
        );
        y += row_h + 6.0;
    }

    // Painter's-order occlusion demo box at bottom-left
    let occ_box = Rect::new(20.0, 408.0, 560.0, 172.0);
    dl.panel(
        occ_box,
        theme.surface.recessed,
        theme.border.hairline,
        theme.radii.panel,
        1.0,
        0.0,
    );
    let card_a = Rect::new(occ_box.x + 16.0, occ_box.y + 22.0, 320.0, 126.0);
    let card_b = Rect::new(occ_box.x + 190.0, occ_box.y + 42.0, 348.0, 108.0);
    dl.panel(
        card_a,
        theme.surface.selection,
        theme.accent.routing,
        6.0,
        1.0,
        0.0,
    );
    dl.text(
        Rect::new(card_a.x + 12.0, card_a.y + 12.0, card_a.w - 24.0, 30.0),
        "CARD A (OCCLUDED BEHIND B)",
        14.0,
        true,
        theme.text.primary,
        TextAlign::Left,
    );
    dl.text(
        Rect::new(card_a.x + 12.0, card_a.y + 52.0, card_a.w - 24.0, 48.0),
        "08B@WWWWWWWWWWWWWW",
        24.0,
        true,
        theme.accent.focus,
        TextAlign::Left,
    );
    // Card B drawn strictly on top of Card A in the SAME base layer!
    dl.panel(
        card_b,
        theme.surface.elevated,
        theme.accent.edit,
        6.0,
        1.5,
        0.25,
    );
    dl.text(
        Rect::new(card_b.x + 14.0, card_b.y + 14.0, card_b.w - 28.0, 26.0),
        "CARD B (OPAQUE FOREGROUND)",
        13.5,
        true,
        theme.accent.edit,
        TextAlign::Left,
    );
    dl.text(
        Rect::new(card_b.x + 14.0, card_b.y + 48.0, card_b.w - 28.0, 44.0),
        "Zero text bleed from Card A behind this surface in single-pass DrawCmd::Glyphs.",
        11.5,
        false,
        theme.text.secondary,
        TextAlign::Left,
    );

    // Right column: All 20 IconId vector micro-icons + rotated & emissive text
    let right_top = Rect::new(596.0, 74.0, logical_w - 616.0, 320.0);
    dl.panel(
        right_top,
        theme.surface.elevated,
        theme.border.hairline,
        theme.radii.panel,
        1.0,
        0.0,
    );
    dl.text(
        Rect::new(
            right_top.x + 14.0,
            right_top.y + 8.0,
            right_top.w - 28.0,
            24.0,
        ),
        "20 VECTOR MICRO-ICONS (IconId · Slug Quadratic Bézier)",
        ui.font.small,
        true,
        theme.text.secondary,
        TextAlign::Left,
    );

    let cols = 5usize;
    let cell_w = (right_top.w - 28.0) / cols as f32;
    let cell_h = 68.0;
    for (idx, icon) in IconId::ALL.into_iter().enumerate() {
        let c = idx % cols;
        let r = idx / cols;
        let cell = Rect::new(
            right_top.x + 14.0 + c as f32 * cell_w,
            right_top.y + 38.0 + r as f32 * cell_h,
            cell_w - 6.0,
            cell_h - 6.0,
        );
        dl.panel(
            cell,
            theme.surface.recessed,
            theme.border.subtle,
            4.0,
            1.0,
            0.0,
        );
        let accent = theme.track_color(idx);
        // Large 28px icon + tiny 12px badge icon side-by-side.
        dl.icon(
            Rect::new(cell.x + 10.0, cell.y + 8.0, 28.0, 28.0),
            icon,
            accent,
            0.0,
            0.0,
        );
        dl.icon(
            Rect::new(cell.right() - 22.0, cell.y + 14.0, 12.0, 12.0),
            icon,
            theme.text.secondary,
            0.0,
            0.0,
        );
        dl.text(
            Rect::new(cell.x + 4.0, cell.bottom() - 19.0, cell.w - 8.0, 16.0),
            format!("{icon:?}"),
            9.5,
            false,
            theme.text.muted,
            TextAlign::Center,
        );
    }

    // Bottom-right: Rotated labels + selective emissive bloom text
    let right_bot = Rect::new(596.0, 408.0, logical_w - 616.0, 172.0);
    dl.panel(
        right_bot,
        theme.surface.recessed,
        theme.border.hairline,
        theme.radii.panel,
        1.0,
        0.0,
    );
    dl.text_transformed(
        [right_bot.x + 76.0, right_bot.y + 86.0],
        "ROT -35°",
        16.0,
        true,
        theme.accent.focus,
        TextAlign::Center,
        (-35.0_f32).to_radians(),
        0.0,
    );
    dl.text_transformed(
        [right_bot.center()[0], right_bot.y + 86.0],
        "GLOW HERO",
        20.0,
        true,
        theme.accent.playhead,
        TextAlign::Center,
        0.0,
        0.65,
    );
    dl.text_transformed(
        [right_bot.right() - 76.0, right_bot.y + 86.0],
        "ROT +35°",
        16.0,
        true,
        theme.accent.modulation,
        TextAlign::Center,
        35.0_f32.to_radians(),
        0.25,
    );

    dl
}

#[test]
fn headless_metal_slug_renders_dark_and_light_1x_and_2x_showcase_pngs() {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target/gpu_slug_previews");
    std::fs::create_dir_all(&out_dir).expect("create target/gpu_slug_previews");

    let logical_w = 1040.0_f32;
    let logical_h = 600.0_f32;

    for (scale, dpi_tag) in [(1.0_f32, "1x"), (2.0_f32, "2x")] {
        let phys_w = (logical_w * scale) as u32;
        let phys_h = (logical_h * scale) as u32;
        let mut gpu = HeadlessGpu::new(phys_w, phys_h).expect("initialize headless Metal GPU");

        for (theme, theme_tag) in [
            (Theme::cadence_dark(), "dark"),
            (Theme::studio_light(), "light"),
        ] {
            let dl = build_slug_showcase_display_list(logical_w, logical_h, scale, &theme);
            assert!(dl.first_missing_glyph().is_none());
            assert!(dl.hit_test(120.0, 120.0) == Some(HitTarget::LensStage));
            let rgba = gpu
                .render_display_list_rgba8(&dl, &theme)
                .expect("render Slug showcase PNG");
            let ratio = distinct_pixel_ratio(&rgba, theme.surface.canvas);
            assert!(
                ratio > 0.15,
                "Slug showcase ({theme_tag} {dpi_tag}) must render rich vector content (ratio={ratio:.4})"
            );
            let out_path = out_dir.join(format!("slug_showcase_{theme_tag}_{dpi_tag}.png"));
            save_rgba8_png(&out_path, phys_w, phys_h, &rgba).expect("save Slug showcase PNG");
        }
    }
}
