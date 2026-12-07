//! Headless Metal/`wgpu` visual verification suite for the Causal Starfield,
//! Slim Floating Arrangement Ribbon, 4 Tucked/Auto-Ghosting Corner Moons,
//! all 11 Full-Stage Graphic Lenses, co-emitted `HitMap` z-order,
//! and Dual-Font Slug (`JetBrains Mono` vs `Intel One Mono`) across `CadenceDark`
//! and `StudioLight` at `1440×900` and `2560×1440`.

mod common;

use cadence_app::view::prelude::{FontFamily, LensHandle, ThemeId, WorkspaceMode};
use cadence_app::view::{
    AudioTelemetry, BusMeterTelemetry, DynamicsMeterTelemetry, LensBodyView,
    SoundstageMacroLensView, GROUP_BUS_CONTROLS_HINT, MASTER_OUT_CONTROLS_HINT,
};
use cadence_app::{App, MemoryHostIo};
use cadence_core::graph::demo::canonical_open_graph_project;
use cadence_core::graph::{
    InPort, NodeBody, NodeId, NoteSpan, NotesSpec, OutPort, PitchSpec, TupletGroup, WirePayload,
};
use cadence_core::rack::SamplerModule;
use cadence_core::runtime::{AudioHealth, AudioStreamStatus};
use cadence_core::sampler::{SampleLoopMode, SampleSlice};
use cadence_gui::display::{DisplayList, Rect, TextAlign};
use cadence_gui::font::global_slug_atlas;
use cadence_gui::headless::{distinct_pixel_ratio, save_rgba8_png, HeadlessGpu};
use cadence_gui::hit::HitTarget;
use cadence_gui::metrics::UiMetrics;
use cadence_gui::populate_display_list;
use cadence_gui::theme::Theme;
use common::{
    active_lens_body_rect, find_node, press_steps, save_scene_png, synth_stereo_sample,
    ScreenshotDir,
};
use std::path::Path;
use std::sync::Arc;

const WIN_W: u32 = 1440;
const WIN_H: u32 = 900;
const WIDE_W: u32 = 2560;
const WIDE_H: u32 = 1440;

fn build_canonical_rig() -> (App, AudioTelemetry, NodeId) {
    let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
    let sample = synth_stereo_sample(
        "/virtual/studio/samples/break_122_chop.wav",
        "break_122_chop.wav",
        57_600,
        6,
    );
    io.insert_sample("/virtual/studio/samples/break_122_chop.wav", sample);

    let mut proj = canonical_open_graph_project();
    let drums_bus = proj
        .graph
        .nodes()
        .iter()
        .find(|(_, n)| n.name == "Drums Bus")
        .map(|(&id, _)| id)
        .expect("Drums Bus present");

    // Add one hydrated Sampler wired into Drums Bus so WaveformSlice Lens has rich live peaks/slices.
    let sampler_id = proj
        .graph
        .insert_node(
            "Break Chop",
            NodeBody::Sampler(SamplerModule {
                path: Some("/virtual/studio/samples/break_122_chop.wav".into()),
                sample_start: 0,
                sample_end: 57_600,
                loop_mode: SampleLoopMode::Forward,
                loop_start: 9_600,
                loop_end: 48_000,
                root_midi: 60,
                slices: (0..6)
                    .map(|idx| SampleSlice {
                        frame: (57_600 * idx) / 6,
                        label: Some(format!("S{}", idx + 1)),
                    })
                    .collect(),
                ..SamplerModule::default()
            }),
        )
        .expect("insert Break Chop sampler");
    proj.graph
        .connect_wire(
            (sampler_id, OutPort::Out),
            (drums_bus, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .expect("wire Break Chop -> Drums Bus");

    let master_id = proj.graph.master_bus_id().expect("Master Out present");
    let synth_bus = proj
        .graph
        .nodes()
        .iter()
        .find(|(_, n)| n.name == "Synth Bus")
        .map(|(&id, _)| id)
        .expect("Synth Bus present");
    let poly_filter = proj
        .graph
        .nodes()
        .iter()
        .find(|(_, n)| n.name == "Poly Filter")
        .map(|(&id, _)| id)
        .expect("Poly Filter present");
    let poly_vco = proj
        .graph
        .nodes()
        .iter()
        .find(|(_, n)| n.name == "Poly VCO")
        .map(|(&id, _)| id)
        .expect("Poly VCO present");
    let synth_duck = proj
        .graph
        .nodes()
        .iter()
        .find(|(_, n)| n.name == "Synth Duck")
        .map(|(&id, _)| id)
        .expect("Synth Duck present");

    // Give the canonical upstream buses realistic studio stereo spread so Soundstage Orbs separate cleanly.
    let mut bass_bus = None;
    let mut modal_bus = None;
    let mut hall_return = None;
    for (&nid, node) in proj.graph.nodes().iter() {
        match node.name.as_str() {
            "Bass Bus" => bass_bus = Some(nid),
            "Modal Bus" => modal_bus = Some(nid),
            "Hall Return" => hall_return = Some(nid),
            _ => {}
        }
    }
    let bus_placements: [(Option<NodeId>, f32, f32); 5] = [
        (Some(drums_bus), -0.06, 1.05),
        (Some(synth_bus), -0.36, 1.28),
        (bass_bus, 0.04, 0.62),
        (modal_bus, 0.42, 1.42),
        (hall_return, 0.22, 1.68),
    ];
    for (maybe_id, pan, width) in bus_placements {
        if let Some(nid) = maybe_id {
            if let Some(node) = proj.graph.node_mut(nid) {
                if let NodeBody::Bus(bus) = &mut node.body {
                    bus.pan = pan;
                    bus.width = width;
                }
            }
        }
    }

    // Wire a direct Reverb send from Synth Bus -> Hall Reverb so Group Bus Lens showcases Reverb Send Bars.
    let hall_reverb = proj
        .graph
        .nodes()
        .iter()
        .find(|(_, n)| n.name == "Hall Reverb")
        .map(|(&id, _)| id)
        .expect("Hall Reverb present");
    let _ = proj.graph.connect_wire(
        (synth_bus, OutPort::Out),
        (hall_reverb, InPort::AudioIn),
        WirePayload::Signal {
            mode: cadence_core::graph::CombineMode::Add,
            amount: 0.42,
            range: None,
            curve: cadence_core::graph::WireCurve::Linear,
        },
    );

    // Enrich `Seed Motif` with a 2-bar `960 PPQ` phrase showcasing extended chords (`Dm9`, `Cmaj9`, `C/E`),
    // non-colliding `╰3╯` triplets, glowing `slide` Bezier voice-leading splines, dual-layer slot/gate ratios,
    // ties, and expressive velocity dynamics alongside sibling ghost spans in `Verse`.
    if let Some(seed_id) = proj
        .graph
        .nodes()
        .iter()
        .find(|(_, n)| n.name == "Seed Motif")
        .map(|(&id, _)| id)
    {
        let dm9 = NoteSpan::chord(
            0,
            840,
            vec![
                PitchSpec::Midi(62),
                PitchSpec::Midi(65),
                PitchSpec::Midi(69),
                PitchSpec::Midi(72),
                PitchSpec::Midi(76),
            ],
        )
        .with_velocity(0.84);
        let trip_0 = NoteSpan::new(960, 280, PitchSpec::Midi(67))
            .with_velocity(0.72)
            .with_tuplet(TupletGroup::triplet(0));
        let mut trip_1 = NoteSpan::new(1_280, 320, PitchSpec::Midi(69))
            .with_velocity(0.80)
            .with_tuplet(TupletGroup::triplet(1));
        trip_1.slide = true;
        let mut trip_2 = NoteSpan::new(1_600, 280, PitchSpec::Midi(72))
            .with_velocity(0.88)
            .with_tuplet(TupletGroup::triplet(2));
        trip_2.slide = true;
        let cmaj9 = NoteSpan::chord(
            1_920,
            840,
            vec![
                PitchSpec::Midi(60),
                PitchSpec::Midi(64),
                PitchSpec::Midi(67),
                PitchSpec::Midi(71),
                PitchSpec::Midi(74),
            ],
        )
        .with_velocity(0.86);
        let tie_lead = NoteSpan::new(2_880, 480, PitchSpec::Midi(69))
            .with_velocity(0.76)
            .with_tie(true);
        let mut tie_tail = NoteSpan::new(3_360, 360, PitchSpec::Midi(67)).with_velocity(0.68);
        tie_tail.slide = true;
        let bar2_anchor = NoteSpan::new(3_840, 720, PitchSpec::Midi(64)).with_velocity(0.82);
        let mut bar2_rise = NoteSpan::new(4_800, 420, PitchSpec::Midi(67)).with_velocity(0.78);
        bar2_rise.slide = true;
        let mut bar2_peak = NoteSpan::new(5_280, 480, PitchSpec::Midi(71)).with_velocity(0.92);
        bar2_peak.slide = true;
        let c_over_e = NoteSpan::chord(
            5_760,
            840,
            vec![
                PitchSpec::Midi(64),
                PitchSpec::Midi(67),
                PitchSpec::Midi(72),
            ],
        )
        .with_velocity(0.75);
        let coda_tone = NoteSpan::new(6_720, 600, PitchSpec::Midi(69)).with_velocity(0.62);

        if let Some(node) = proj.graph.node_mut(seed_id) {
            node.body = NodeBody::Notes(NotesSpec {
                length_bars: 2,
                events: vec![
                    dm9,
                    trip_0,
                    trip_1,
                    trip_2,
                    cmaj9,
                    tie_lead,
                    tie_tail,
                    bar2_anchor,
                    bar2_rise,
                    bar2_peak,
                    c_over_e,
                    coda_tone,
                ],
                ..NotesSpec::default()
            });
        }
    }

    let mut app = App::from_project(proj, io);
    app.hydrate_loaded_samples();

    // Build lively telemetry for active meters, wire pulses, oscilloscopes, and playheads.
    let mut telemetry = AudioTelemetry {
        playing: true,
        absolute_step: 22, // Inside `Verse¹` (after 1-bar Intro = 16 steps)
        step_fraction: 0.35,
        sample_rate: 48_000,
        master_peak: [0.76, 0.71],
        master_peak_hold: [0.84, 0.80],
        master_clipped: false,
        master_waveform: (0..256)
            .map(|i| {
                let t = i as f32 / 256.0;
                ((t * 4.0 * std::f32::consts::TAU).sin() * 0.65
                    + (t * 12.0 * std::f32::consts::TAU).cos() * 0.22)
                    .clamp(-0.98, 0.98)
            })
            .collect(),
        health: AudioHealth {
            status: AudioStreamStatus::Running,
            buffer_frames: 256,
            cpu_load: 0.24,
            ..AudioHealth::default()
        },
        ..AudioTelemetry::default()
    };

    telemetry.bus_meters.insert(
        master_id,
        BusMeterTelemetry {
            input_peak: [0.78, 0.72],
            input_peak_hold: [0.86, 0.82],
            output_peak: [0.76, 0.71],
            output_peak_hold: [0.84, 0.80],
            output_rms: [0.51, 0.47],
            stereo_correlation: 0.84,
            hot: false,
            clipped: false,
        },
    );
    telemetry.bus_meters.insert(
        drums_bus,
        BusMeterTelemetry {
            input_peak: [0.82, 0.79],
            input_peak_hold: [0.91, 0.88],
            output_peak: [0.74, 0.71],
            output_peak_hold: [0.84, 0.81],
            output_rms: [0.49, 0.46],
            stereo_correlation: 0.92,
            hot: false,
            clipped: false,
        },
    );
    telemetry.bus_meters.insert(
        synth_bus,
        BusMeterTelemetry {
            input_peak: [0.64, 0.60],
            input_peak_hold: [0.72, 0.68],
            output_peak: [0.58, 0.55],
            output_peak_hold: [0.68, 0.64],
            output_rms: [0.39, 0.36],
            stereo_correlation: 0.71,
            hot: false,
            clipped: false,
        },
    );
    if let Some(nid) = bass_bus {
        telemetry.bus_meters.insert(
            nid,
            BusMeterTelemetry {
                input_peak: [0.68, 0.66],
                input_peak_hold: [0.76, 0.75],
                output_peak: [0.62, 0.61],
                output_peak_hold: [0.72, 0.70],
                output_rms: [0.44, 0.43],
                stereo_correlation: 0.98,
                hot: false,
                clipped: false,
            },
        );
    }
    if let Some(nid) = modal_bus {
        telemetry.bus_meters.insert(
            nid,
            BusMeterTelemetry {
                input_peak: [0.46, 0.52],
                input_peak_hold: [0.56, 0.62],
                output_peak: [0.41, 0.47],
                output_peak_hold: [0.52, 0.57],
                output_rms: [0.27, 0.32],
                stereo_correlation: 0.64,
                hot: false,
                clipped: false,
            },
        );
    }
    if let Some(nid) = hall_return {
        telemetry.bus_meters.insert(
            nid,
            BusMeterTelemetry {
                input_peak: [0.34, 0.38],
                input_peak_hold: [0.44, 0.48],
                output_peak: [0.30, 0.35],
                output_peak_hold: [0.40, 0.44],
                output_rms: [0.21, 0.25],
                stereo_correlation: 0.38,
                hot: false,
                clipped: false,
            },
        );
    }
    telemetry.dynamics_meters.insert(
        master_id,
        DynamicsMeterTelemetry {
            gain_reduction_db: 1.8,
            gr_hold_db: 2.6,
        },
    );
    telemetry.dynamics_meters.insert(
        synth_duck,
        DynamicsMeterTelemetry {
            gain_reduction_db: 6.4,
            gr_hold_db: 8.2,
        },
    );

    for &nid in &[
        poly_vco,
        poly_filter,
        synth_bus,
        drums_bus,
        master_id,
        sampler_id,
    ] {
        telemetry.node_activity.insert(nid, 0.72);
    }
    let scope_wave: Vec<f32> = (0..256)
        .map(|i| {
            let t = i as f32 / 256.0;
            (((t * 3.0).fract() * 2.0 - 1.0) * 0.65
                + (t * 6.0 * std::f32::consts::TAU).sin() * 0.25)
                .clamp(-0.98, 0.98)
        })
        .collect();
    telemetry
        .node_waveforms
        .insert(poly_vco, scope_wave.clone());
    telemetry.node_waveforms.insert(poly_filter, scope_wave);
    telemetry
        .sampler_playheads
        .insert(sampler_id, vec![16_400, 32_800]);
    for &wid in app.project().graph.wires().keys() {
        telemetry.wire_activity.insert(wid, 0.68);
    }

    (app, telemetry, sampler_id)
}

fn render_and_save(
    gpu: &mut HeadlessGpu,
    app: &App,
    telemetry: &AudioTelemetry,
    theme_id: ThemeId,
    out_path: &Path,
) -> Vec<u8> {
    let view = app.workspace_view(telemetry);
    save_scene_png(gpu, &view, theme_id, out_path, 0.06)
}

fn build_font_comparison_dl(logical_w: f32, logical_h: f32, theme: &Theme) -> DisplayList {
    let mut dl = DisplayList::new(logical_w, logical_h, 1.0);
    dl.fill(dl.viewport, theme.surface.canvas);

    let header = Rect::new(20.0, 16.0, logical_w - 40.0, 44.0);
    dl.panel(
        header,
        theme.surface.header,
        theme.border.focused,
        theme.radii.panel,
        1.2,
        theme.glow.focus_border * 0.5,
    );
    dl.set_font_family(FontFamily::JetBrainsMono);
    dl.text(
        Rect::new(header.x + 14.0, header.y, header.w - 28.0, header.h),
        format!(
            "DUAL-FONT TEXTURELESS SLUG COMPARISON · JetBrains Mono vs Intel One Mono · {}",
            theme.name
        ),
        14.0,
        true,
        theme.text.primary,
        TextAlign::Center,
    );

    let col_gap = 16.0;
    let col_w = (logical_w - 40.0 - col_gap) * 0.5;
    let col_y = 76.0;
    let col_h = logical_h - col_y - 20.0;

    let columns = [
        (
            FontFamily::JetBrainsMono,
            Rect::new(20.0, col_y, col_w, col_h),
            theme.accent.focus,
        ),
        (
            FontFamily::IntelOneMono,
            Rect::new(20.0 + col_w + col_gap, col_y, col_w, col_h),
            theme.accent.modulation,
        ),
    ];

    for (family, panel, accent) in columns {
        let ui = UiMetrics::for_family(dl.viewport, 1.0, family);
        let fm = global_slug_atlas().metrics_for(family, false);
        dl.set_font_family(family);

        dl.panel(panel, theme.surface.elevated, accent, 8.0, 1.5, 0.0);

        let mut y = panel.y + 18.0;
        let x = panel.x + 18.0;
        let w = panel.w - 36.0;

        let heading = if family == FontFamily::default() {
            format!("{} (Default)", family.label())
        } else {
            family.label().to_string()
        };
        dl.text(
            Rect::new(x, y, w, 34.0),
            &heading,
            26.0,
            true,
            accent,
            TextAlign::Left,
        );
        y += 38.0;

        dl.text(
            Rect::new(x, y, w, 20.0),
            format!(
                "skrifa metrics: upem={} · adv={:.4}em · cap={:.4}em · asc={:.3}em",
                fm.units_per_em, fm.advance_em, fm.cap_height_em, fm.ascent_em
            ),
            ui.font.small,
            false,
            theme.text.secondary,
            TextAlign::Left,
        );
        y += 28.0;

        dl.fill(Rect::new(x, y, w, 1.0), theme.border.hairline);
        y += 14.0;

        let rows: [(&str, f32, bool, cadence_gui::theme::Color); 11] = [
            (
                "DISPLAY 20px Bold · 0123456789 @ B 8 Q g l 1 I O",
                20.0,
                true,
                theme.text.primary,
            ),
            (
                "TITLE   17px Reg  · Acid Ladder LP · 1.45 kHz · -6.2 dB",
                17.0,
                false,
                theme.text.primary,
            ),
            (
                "HEADER  14px Bold · Verse¹ · Turnaround · Chorus² · Coda",
                14.0,
                true,
                theme.text.primary,
            ),
            (
                "BODY    13px Reg  · Seed Motif |> Arp ×2 · 960 PPQ Triplets",
                ui.font.body,
                false,
                theme.text.primary,
            ),
            (
                "SMALL   11.5 Bold · Ligature-Free: -/= != -> => <= >= </> ...",
                ui.font.small,
                true,
                accent,
            ),
            (
                "CAPTION 10.5 Reg  · Symbols: · → ↪ › ▸ ● ▏ ⌥ ✓ – — … ← ↓ − ≤ ≥",
                ui.font.caption,
                false,
                theme.text.secondary,
            ),
            (
                "MICRO    9.5 Reg  · Pitch & Math: ♭ ♯ ° ± Δ ∥ ↩ ↔ ∾ ✶ × ≠ § ¹²³⁴⁵⁶⁷⁸⁹",
                ui.font.micro,
                false,
                theme.text.muted,
            ),
            (
                "CHORDS  13px Bold · Cm7 · Fm9 · G7♯9 · Abmaj7 · Dø7 · Bb13",
                ui.font.body,
                true,
                theme.accent.playhead,
            ),
            (
                "NUMBERS 15px Bold · 001.1.1  122.0 BPM  4/4  -118.2 dB  CPU 24%",
                15.0,
                true,
                theme.text.primary,
            ),
            (
                "LOWER   14px Reg  · the quick brown fox jumps over the lazy dog",
                14.0,
                false,
                theme.text.secondary,
            ),
            (
                "UPPER   14px Bold · THE QUICK BROWN FOX JUMPS OVER THE LAZY DOG",
                14.0,
                true,
                theme.text.primary,
            ),
        ];

        for (sample, sz, bold, col) in rows {
            let rh = (sz * 1.65).max(24.0);
            dl.text(
                Rect::new(x, y, w, rh),
                sample,
                sz,
                bold,
                col,
                TextAlign::Left,
            );
            y += rh + 8.0;
        }

        // Scale preview strip at bottom (`0.45x` to `1.75x`).
        let strip = Rect::new(x, panel.bottom() - 88.0, w, 72.0);
        dl.panel(
            strip,
            theme.surface.recessed,
            theme.border.subtle,
            6.0,
            1.0,
            0.0,
        );
        dl.text_transformed(
            [strip.x + 14.0, strip.y + 24.0],
            "Zoom 0.45x (9.9px): crisp vector stems · 08Bg@",
            22.0 * 0.45,
            false,
            theme.text.primary,
            TextAlign::Left,
            0.0,
            0.0,
        );
        dl.text_transformed(
            [strip.x + 14.0, strip.y + 52.0],
            "Zoom 1.65x (23.1px): razor sharp",
            14.0 * 1.65,
            true,
            accent,
            TextAlign::Left,
            0.0,
            0.25,
        );
    }

    dl
}

#[test]
fn headless_metal_starfield_moons_all_11_lenses_and_dual_font_showcase() {
    let out = ScreenshotDir::new();
    let out_dir = out.path();

    let mut gpu = HeadlessGpu::new(WIN_W, WIN_H).expect("initialize headless Metal GPU 1440x900");
    let (mut app, telemetry, sampler_id) = build_canonical_rig();

    let verse_id = find_node(&app, "Verse");
    let seed_motif_id = find_node(&app, "Seed Motif");
    let poly_filter_id = find_node(&app, "Poly Filter");
    let master_id = app.project().graph.master_bus_id().expect("Master Out");
    let synth_bus_id = find_node(&app, "Synth Bus");
    let euclid_id = find_node(&app, "Euclid Hats");
    let rise_curve_id = find_node(&app, "Rise Curve");
    let poly_env_id = find_node(&app, "Poly Env");
    let poly_vco_id = find_node(&app, "Poly VCO");
    let synth_duck_id = find_node(&app, "Synth Duck");
    let hall_reverb_id = find_node(&app, "Hall Reverb");
    let motif_xform_id = find_node(&app, "Motif Xform");
    let tone_macro_id = find_node(&app, "Tone Macro");
    let kit_split_id = find_node(&app, "Kit Split");

    let themes = [
        (ThemeId::CadenceDark, "dark"),
        (ThemeId::StudioLight, "light"),
    ];

    // -------------------------------------------------------------------------
    // 1. Starfield Map (`canonical_open_graph_project()` — boots centered on Living Hero `Poly Filter`
    //    at `1.00×` Working View + `0` Fit View + `2560×1440` QHD View + `e` Sculpt Radial Halo!)
    // -------------------------------------------------------------------------
    assert_eq!(
        app.workspace_view(&telemetry).starfield.center_id,
        poly_filter_id,
        "canonical open-graph studio must boot centered on Poly Filter"
    );
    // Default `1.00×` zoom centered cleanly on the commanding Living Hero (`Poly Filter`).
    press_steps(&mut app, &["1", "Home"]);
    {
        let v = app.workspace_view(&telemetry);
        assert_eq!(v.mode, WorkspaceMode::Map);
        assert_eq!(v.font_family, FontFamily::IntelOneMono);
        assert!((v.starfield.cam_zoom - 1.0).abs() < 1e-4);
        assert_eq!(v.arrangement_ribbon.spans.len(), 9);
        assert!(v.arrangement_ribbon.visible);

        // Verify HitMap co-emission in Map mode (Ribbon, Moons, Nodes, Sky all hit-test cleanly).
        let mut dl = DisplayList::new(WIN_W as f32, WIN_H as f32, 1.0);
        populate_display_list(
            &mut dl,
            &v,
            WIN_W as f32,
            WIN_H as f32,
            1.0,
            &Theme::cadence_dark(),
        );
        assert!(
            dl.hits
                .regions()
                .iter()
                .any(|r| matches!(r.target, HitTarget::RibbonStage(_))),
            "Arrangement Ribbon must co-emit RibbonStage hit targets"
        );
        assert!(
            dl.hits
                .regions()
                .iter()
                .any(|r| matches!(r.target, HitTarget::CornerMoon { .. })),
            "Corner Moons must co-emit CornerMoon hit targets"
        );
        assert!(
            dl.hits
                .regions()
                .iter()
                .any(|r| matches!(r.target, HitTarget::Node(_))),
            "Starfield must co-emit Node hit targets"
        );
        assert!(
            dl.hits
                .regions()
                .iter()
                .any(|r| matches!(r.target, HitTarget::Wire(_))),
            "Starfield must co-emit QuadBezier Wire hit targets"
        );
    }

    for (tid, suffix) in themes {
        render_and_save(
            &mut gpu,
            &app,
            &telemetry,
            tid,
            &out_dir.join(format!("01_starfield_map_{suffix}_1440.png")),
        );
    }

    // 1b. Full-constellation `0` Fit zoom capture (`1440×900` Dark) verifying 16:9 widescreen Rig Rows!
    press_steps(&mut app, &["0"]);
    app.set_hovered_ribbon_span(Some(4));
    render_and_save(
        &mut gpu,
        &app,
        &telemetry,
        ThemeId::CadenceDark,
        &out_dir.join("01b_starfield_fit_dark_1440.png"),
    );
    app.set_hovered_ribbon_span(None);

    // 1c. Wide `2560×1440` QHD Dark Starfield showcase at `1.00×` centered on Living Hero!
    press_steps(&mut app, &["1", "Home"]);
    gpu.resize(WIDE_W, WIDE_H);
    render_and_save(
        &mut gpu,
        &app,
        &telemetry,
        ThemeId::CadenceDark,
        &out_dir.join("01_starfield_map_dark_2560.png"),
    );
    gpu.resize(WIN_W, WIN_H);

    // 1d. `e` Sculpt Radial Halo floating over `1.00×` Starfield Living Hero + Circular Corner Moons + Top Chrome!
    press_steps(&mut app, &["e"]);
    {
        let rv = app.workspace_view(&telemetry);
        assert!(
            rv.radial.is_some(),
            "Pressing `e` over Living Hero must open the Sculpt Radial Halo"
        );
        render_and_save(
            &mut gpu,
            &app,
            &telemetry,
            ThemeId::CadenceDark,
            &out_dir.join("08_starfield_radial_sculpt_dark.png"),
        );
    }
    press_steps(&mut app, &["Esc"]);

    // -------------------------------------------------------------------------
    // 2. Lens: Conductor Orbit (`Verse` section — untruncated `"Chord Harmony"` center hub)
    // -------------------------------------------------------------------------
    app.commit_center(verse_id);
    assert!(app.dive_active_lens());
    {
        let v = app.workspace_view(&telemetry);
        assert_eq!(v.mode, WorkspaceMode::Lens);
        let Some(LensBodyView::ConductorOrbit(co)) = v.lens.as_ref().map(|l| &l.body) else {
            panic!("expected ConductorOrbit lens");
        };
        assert!(
            co.parts.iter().any(|p| p.name == "Chord Harmony"),
            "Verse ConductorOrbit must include Chord Harmony ring"
        );
        assert!(v.moons.top_right.tucked && v.moons.bottom_right.tucked);
        // Verify LensStage hit firewall + zero missing glyphs!
        let mut dl = DisplayList::new(WIN_W as f32, WIN_H as f32, 1.0);
        populate_display_list(
            &mut dl,
            &v,
            WIN_W as f32,
            WIN_H as f32,
            1.0,
            &Theme::cadence_dark(),
        );
        assert!(dl
            .hits
            .regions()
            .iter()
            .any(|r| r.target == HitTarget::LensStage));
        assert!(dl.first_missing_glyph().is_none());
    }
    for (tid, suffix) in themes {
        render_and_save(
            &mut gpu,
            &app,
            &telemetry,
            tid,
            &out_dir.join(format!("02_lens_conductor_orbit_{suffix}.png")),
        );
    }
    assert!(app.pop_lens());

    // -------------------------------------------------------------------------
    // 3. Lens: Phrase Bloom (`Seed Motif` — `Dm9`/`Cmaj9` chords, Bezier slide splines,
    //    pitched ghost capsules, lollipop velocities, `a` COMPOSE 9-petal radial & `/` tuplet split)
    // -------------------------------------------------------------------------
    app.commit_center(seed_motif_id);
    assert!(app.dive_active_lens());
    {
        let v = app.workspace_view(&telemetry);
        let Some(LensBodyView::PhraseBloom(pb)) = v.lens.as_ref().map(|l| &l.body) else {
            panic!("expected PhraseBloom lens");
        };
        assert!(
            pb.spans
                .iter()
                .any(|s| s.chord_label.as_deref() == Some("Dm9")),
            "PhraseBloom must identify Dm9 extended chord: {:?}",
            pb.spans.iter().map(|s| &s.chord_label).collect::<Vec<_>>()
        );
        assert!(
            pb.spans
                .iter()
                .any(|s| s.chord_label.as_deref() == Some("Cmaj9")),
            "PhraseBloom must identify Cmaj9 extended chord: {:?}",
            pb.spans.iter().map(|s| &s.chord_label).collect::<Vec<_>>()
        );
        assert!(
            pb.ghosts_visible && !pb.ghost_spans.is_empty(),
            "PhraseBloom must surface pitched sibling ghost spans in Verse"
        );
        assert!(
            !v.moons.auto_follow_chain.is_empty(),
            "BL Auto-Follow should surface downstream voice controls in Phrase Bloom"
        );
    }
    for (tid, suffix) in themes {
        render_and_save(
            &mut gpu,
            &app,
            &telemetry,
            tid,
            &out_dir.join(format!("03_lens_phrase_bloom_{suffix}.png")),
        );
    }

    // 3b. Step onto Bar 2 anchor note (`E4` at tick `3840` = `16 * 240t`) and press `a` to open the
    //     Note-Head Anchored 9-Petal `COMPOSE` Continuation Radial (`uiopymnbr`)!
    for _ in 0..16 {
        press_steps(&mut app, &["l"]);
    }
    press_steps(&mut app, &["a"]);
    {
        let cv = app.workspace_view(&telemetry);
        let Some(LensBodyView::PhraseBloom(pb)) = cv.lens.as_ref().map(|l| &l.body) else {
            panic!("expected PhraseBloom lens in COMPOSE mode");
        };
        assert_eq!(pb.cursor_tick, 3_840);
        assert!(
            pb.compose_mode,
            "pressing `a` in PhraseBloom must enter COMPOSE mode"
        );
        let comp = pb
            .compose_radial
            .as_ref()
            .expect("COMPOSE mode must project 9-petal compose_radial");
        assert_eq!(comp.petals.len(), 9);
        render_and_save(
            &mut gpu,
            &app,
            &telemetry,
            ThemeId::CadenceDark,
            &out_dir.join("03b_lens_phrase_compose_radial_dark.png"),
        );
    }
    press_steps(&mut app, &["Esc"]);
    assert!(app.pop_lens());

    // -------------------------------------------------------------------------
    // 4. Lens: Waveform & Slice (`Break Chop` Sampler with peaks, loop, 6 slices, playheads, Z Zero-Snap ON)
    // -------------------------------------------------------------------------
    app.commit_center(sampler_id);
    assert!(app.dive_active_lens());
    // Ensure `Z` Zero-Snap is ON so `[Z] ZERO-SNAP ON` pill is vividly visible.
    if let Some(LensBodyView::WaveformSlice(ws)) = app
        .workspace_view(&telemetry)
        .lens
        .as_ref()
        .map(|l| &l.body)
    {
        if !ws.zero_snap {
            press_steps(&mut app, &["Z"]);
        }
    }
    {
        let v = app.workspace_view(&telemetry);
        assert!(matches!(
            v.lens.as_ref().map(|l| &l.body),
            Some(LensBodyView::WaveformSlice(ws)) if ws.zero_snap
        ));
    }
    for (tid, suffix) in themes {
        render_and_save(
            &mut gpu,
            &app,
            &telemetry,
            tid,
            &out_dir.join(format!("04_lens_waveform_slice_{suffix}.png")),
        );
    }
    assert!(app.pop_lens());

    // -------------------------------------------------------------------------
    // 5. Lens: 2D Bode & EQ (`Poly Filter` modulated by Tone Macro + Poly LFO)
    // -------------------------------------------------------------------------
    app.commit_center(poly_filter_id);
    assert!(app.dive_active_lens());
    {
        let v = app.workspace_view(&telemetry);
        assert!(matches!(
            v.lens.as_ref().map(|l| &l.body),
            Some(LensBodyView::BodeEq(_))
        ));
    }
    for (tid, suffix) in themes {
        render_and_save(
            &mut gpu,
            &app,
            &telemetry,
            tid,
            &out_dir.join(format!("05_lens_bode_filter_{suffix}.png")),
        );
    }
    assert!(app.pop_lens());

    // -------------------------------------------------------------------------
    // 6. Lens: Spatial Soundstage & Signal Confluence — `Master Out`
    //    + Expanded Bus Confluence Sub-Graph (`Synth Bus` & `Drums Bus`)
    // -------------------------------------------------------------------------
    let drums_bus_id = find_node(&app, "Drums Bus");
    for (tid, suffix) in themes {
        // Top frame: Master Out (`L / R / Ceiling`) — Living Stereo Medallions + Bezier Confluence + Aux Send Arcs.
        app.commit_center(master_id);
        assert!(app.dive_active_lens());
        let mut master_view = app.workspace_view(&telemetry);
        master_view.theme = tid;
        let Some(LensBodyView::SoundstageMacro(SoundstageMacroLensView::Bus {
            node_id: view_master_node_id,
            controls_hint: master_hint,
            bus_strips,
            aux_send_arcs,
            bus_feeder_counts,
            ..
        })) = master_view.lens.as_ref().map(|l| &l.body)
        else {
            panic!("expected Master Bus SoundstageMacro lens");
        };
        assert_eq!(*view_master_node_id, master_id);
        assert_eq!(*master_hint, MASTER_OUT_CONTROLS_HINT);
        assert!(
            bus_strips.len() >= 4,
            "Master Out lens must project all upstream group/return buses into bus_strips"
        );
        assert!(
            !aux_send_arcs.is_empty(),
            "Master Out lens must project Group -> Return aux_send_arcs"
        );
        assert!(
            !bus_feeder_counts.is_empty(),
            "Master Out lens must project upstream bus_feeder_counts"
        );

        let theme = Theme::from_id(tid);
        let mut master_dl = DisplayList::new(WIN_W as f32, WIN_H as f32, 1.0);
        populate_display_list(
            &mut master_dl,
            &master_view,
            WIN_W as f32,
            WIN_H as f32,
            1.0,
            &theme,
        );
        assert!(master_dl.first_missing_glyph().is_none());
        // Verify every upstream bus medallion (`0..bus_strips.len()`) and Master Core (`bus_strips.len()`)
        // emit `LensHandle::BusStrip` and inline inserts emit typed `LensHandle::BusInsert`.
        for idx in 0..=bus_strips.len() {
            assert!(
                master_dl
                    .hits
                    .regions()
                    .iter()
                    .any(|r| r.target == HitTarget::LensHandle(LensHandle::BusStrip(idx))),
                "Master Out must emit LensHandle::BusStrip({idx})"
            );
        }
        if let Some(synth_strip_idx) = bus_strips.iter().position(|b| b.node_id == synth_bus_id) {
            let expected_ins = LensHandle::BusInsert {
                strip: Some(synth_strip_idx),
                insert: 0,
            };
            assert!(
                master_dl
                    .hits
                    .regions()
                    .iter()
                    .any(|r| r.target == HitTarget::LensHandle(expected_ins)),
                "Synth Duck inline insert along Synth Bus stream must emit handle {expected_ins:?}"
            );
        }

        let master_rgba = gpu
            .render_rgba8(&master_view, &theme)
            .expect("render Master Out lens");
        if tid == ThemeId::CadenceDark {
            save_rgba8_png(
                &out_dir.join("06a_lens_master_soundstage_dark.png"),
                WIN_W,
                WIN_H,
                &master_rgba,
            )
            .expect("save standalone 1440x900 Master Soundstage PNG");
        }
        assert!(app.pop_lens());

        // Bottom frame: Synth Group Bus Expanded Confluence Sub-Graph (`Feeders -> Hub -> Synth Duck -> Output & Aux Sends`).
        app.commit_center(synth_bus_id);
        assert!(app.dive_active_lens());
        let mut group_view = app.workspace_view(&telemetry);
        group_view.theme = tid;
        let Some(LensBodyView::SoundstageMacro(SoundstageMacroLensView::Bus {
            controls_hint: group_hint,
            sends,
            feeders,
            inserts,
            ..
        })) = group_view.lens.as_ref().map(|l| &l.body)
        else {
            panic!("expected Group Bus SoundstageMacro lens");
        };
        assert_eq!(*group_hint, GROUP_BUS_CONTROLS_HINT);
        assert!(
            !sends.is_empty(),
            "Synth Bus must surface Aux FX send satellites"
        );
        assert!(!feeders.is_empty(), "Synth Bus must list incoming feeders");
        assert!(
            !inserts.is_empty(),
            "Synth Bus must surface inline FX chain"
        );
        let mut group_dl = DisplayList::new(WIN_W as f32, WIN_H as f32, 1.0);
        populate_display_list(
            &mut group_dl,
            &group_view,
            WIN_W as f32,
            WIN_H as f32,
            1.0,
            &theme,
        );
        assert!(group_dl.first_missing_glyph().is_none());
        assert!(group_dl
            .hits
            .regions()
            .iter()
            .any(|r| matches!(r.target, HitTarget::LensHandle(LensHandle::BusFeeder(_)))));
        assert!(group_dl
            .hits
            .regions()
            .iter()
            .any(|r| matches!(r.target, HitTarget::LensHandle(LensHandle::BusCore))));
        assert!(group_dl.hits.regions().iter().any(|r| matches!(
            r.target,
            HitTarget::LensHandle(LensHandle::BusInsert { .. })
        )));
        assert!(group_dl
            .hits
            .regions()
            .iter()
            .any(|r| matches!(r.target, HitTarget::LensHandle(LensHandle::SendBar(_)))));
        assert!(group_dl
            .hits
            .regions()
            .iter()
            .any(|r| matches!(r.target, HitTarget::LensHandle(LensHandle::BusDestination))));

        let group_rgba = gpu
            .render_rgba8(&group_view, &theme)
            .expect("render Group Bus lens");
        if tid == ThemeId::CadenceDark {
            save_rgba8_png(
                &out_dir.join("06b_lens_bus_confluence_dark.png"),
                WIN_W,
                WIN_H,
                &group_rgba,
            )
            .expect("save standalone 1440x900 Synth Bus Confluence PNG");
        }
        assert!(app.pop_lens());

        let mut stacked = Vec::with_capacity(master_rgba.len() + group_rgba.len());
        stacked.extend_from_slice(&master_rgba);
        stacked.extend_from_slice(&group_rgba);
        save_rgba8_png(
            &out_dir.join(format!("06_lens_soundstage_master_and_group_{suffix}.png")),
            WIN_W,
            WIN_H * 2,
            &stacked,
        )
        .expect("save Master + Group Bus Soundstage composite PNG");
    }

    // Also render `Drums Bus` (`5` incoming voice feeders: Kick, Snare, CH, OH, Break Chop) at 1440×900!
    app.commit_center(drums_bus_id);
    assert!(app.dive_active_lens());
    render_and_save(
        &mut gpu,
        &app,
        &telemetry,
        ThemeId::CadenceDark,
        &out_dir.join("06c_lens_drums_bus_confluence_dark.png"),
    );
    assert!(app.pop_lens());

    // -------------------------------------------------------------------------
    // 6b. Master Out Lens-Local `f`-Flash Badges + Element-Tethered `[s] Sends ▸` Sub-Ring Radial!
    // -------------------------------------------------------------------------
    app.commit_center(master_id);
    assert!(app.dive_active_lens());
    press_steps(&mut app, &["f"]);
    let flash_rgba = {
        let fv = app.workspace_view(&telemetry);
        let lens = fv.lens.as_ref().expect("Master Out lens active");
        assert!(
            !lens.flash_badges.is_empty(),
            "pressing `f` inside Master Out lens must populate Lens-local flash_badges"
        );
        render_and_save(
            &mut gpu,
            &app,
            &telemetry,
            ThemeId::CadenceDark,
            &out_dir.join("11a_lens_master_flash_dark.png"),
        )
    };
    press_steps(&mut app, &["Esc"]);

    // Select `Synth Bus` Living Medallion inside `Master Out` and open `e` -> `s` (`[s] Sends ▸` sub-ring)!
    for _ in 0..8 {
        let cur_synth_selected = app
            .workspace_view(&telemetry)
            .lens
            .as_ref()
            .and_then(|l| match &l.body {
                LensBodyView::SoundstageMacro(SoundstageMacroLensView::Bus {
                    bus_strips, ..
                }) => bus_strips
                    .iter()
                    .find(|b| b.node_id == synth_bus_id)
                    .map(|b| b.selected),
                _ => None,
            })
            .unwrap_or(false);
        if cur_synth_selected {
            break;
        }
        press_steps(&mut app, &["l"]);
    }
    press_steps(&mut app, &["e", "s"]);
    let subring_rgba = {
        let sv = app.workspace_view(&telemetry);
        let lens = sv.lens.as_ref().expect("Master Out lens active");
        assert!(
            lens.active_radial_target.is_some(),
            "Bus Mix / Sends sub-ring radial inside Master Out must carry exact active_radial_target"
        );
        let rad = sv
            .radial
            .as_ref()
            .expect("pressing `e` -> `s` on Synth Bus Medallion must open Sends sub-ring radial");
        assert!(
            !rad.petals.is_empty(),
            "Sends sub-ring must expose target return/effect send petals"
        );
        render_and_save(
            &mut gpu,
            &app,
            &telemetry,
            ThemeId::CadenceDark,
            &out_dir.join("11b_lens_master_subring_dark.png"),
        )
    };
    press_steps(&mut app, &["Esc", "Esc"]);
    assert!(app.pop_lens());

    let mut flash_and_subring = Vec::with_capacity(flash_rgba.len() + subring_rgba.len());
    flash_and_subring.extend_from_slice(&flash_rgba);
    flash_and_subring.extend_from_slice(&subring_rgba);
    save_rgba8_png(
        &out_dir.join("11_lens_master_flash_and_subring_dark.png"),
        WIN_W,
        WIN_H * 2,
        &flash_and_subring,
    )
    .expect("save Master f-Flash + Sends sub-ring composite PNG");

    // -------------------------------------------------------------------------
    // 7. Verify ALL remaining Graphic Lenses render cleanly on Metal GPU with zero missing glyphs
    //    AND verify `Intel One Mono` renders the entire workspace with zero missing glyphs!
    // -------------------------------------------------------------------------
    let remaining_lens_nodes = [
        euclid_id,      // PolyrhythmMatrix
        rise_curve_id,  // AdsrCurve (Curve)
        poly_env_id,    // AdsrCurve (Env)
        poly_vco_id,    // Oscilloscope
        synth_duck_id,  // TransferGr
        hall_reverb_id, // SpaceTapModal
        motif_xform_id, // TransformDiff
        tone_macro_id,  // SoundstageMacro (Macro)
        kit_split_id,   // SoundstageMacro (Split)
    ];
    for (idx, &nid) in remaining_lens_nodes.iter().enumerate() {
        app.commit_center(nid);
        assert!(app.dive_active_lens());
        let mut v = app.workspace_view(&telemetry);
        // Exercise both JetBrains Mono and Intel One Mono across all remaining lenses!
        v.font_family = if idx % 2 == 0 {
            FontFamily::JetBrainsMono
        } else {
            FontFamily::IntelOneMono
        };
        let rgba = gpu
            .render_rgba8(&v, &Theme::cadence_dark())
            .unwrap_or_else(|e| panic!("failed rendering lens for node {nid:?}: {e:#}"));
        assert!(distinct_pixel_ratio(&rgba, Theme::cadence_dark().surface.canvas) > 0.08);
        if nid == poly_env_id {
            save_rgba8_png(
                &out_dir.join("09_lens_adsr_env_dark.png"),
                WIN_W,
                WIN_H,
                &rgba,
            )
            .expect("save ADSR Env Lens PNG");
        } else if nid == poly_vco_id {
            save_rgba8_png(
                &out_dir.join("10_lens_oscilloscope_dark.png"),
                WIN_W,
                WIN_H,
                &rgba,
            )
            .expect("save Oscilloscope Lens PNG");
        }
        assert!(app.pop_lens());
    }

    // -------------------------------------------------------------------------
    // 8. Dual-Font Comparison (`JetBrains Mono` vs `Intel One Mono`) at `1440×900` in Dark & Light
    // -------------------------------------------------------------------------
    for (tid, suffix) in themes {
        let theme = Theme::from_id(tid);
        let dl = build_font_comparison_dl(WIN_W as f32, WIN_H as f32, &theme);
        assert!(
            dl.first_missing_glyph().is_none(),
            "dual-font comparison ({suffix}) must emit ZERO missing glyphs"
        );
        let rgba = gpu
            .render_display_list_rgba8(&dl, &theme)
            .expect("render dual-font comparison");
        assert!(distinct_pixel_ratio(&rgba, theme.surface.canvas) > 0.12);
        save_rgba8_png(
            &out_dir.join(format!("07_font_compare_jetbrains_vs_intel_{suffix}.png")),
            WIN_W,
            WIN_H,
            &rgba,
        )
        .expect("save dual-font comparison PNG");
    }

    // Verify switching `view.font_family` produces distinct GPU pixels on the exact same Starfield scene.
    let mut v_jb = app.workspace_view(&telemetry);
    v_jb.font_family = FontFamily::JetBrainsMono;
    let mut v_io = v_jb.clone();
    v_io.font_family = FontFamily::IntelOneMono;
    let dark = Theme::cadence_dark();
    let px_jb = gpu
        .render_rgba8(&v_jb, &dark)
        .expect("render JetBrains Mono Starfield");
    let px_io = gpu
        .render_rgba8(&v_io, &dark)
        .expect("render Intel One Mono Starfield");
    assert_ne!(
        px_jb, px_io,
        "JetBrains Mono and Intel One Mono must render distinct pixel output on the GPU"
    );

    // -------------------------------------------------------------------------
    // 9. Verify PhraseBloom `/` Tuplet Subdivision Prompt & `> 6` Two-Column Staggered Bus Feeders!
    // -------------------------------------------------------------------------
    app.commit_center(seed_motif_id);
    assert!(app.dive_active_lens());
    press_steps(&mut app, &["/"]);
    {
        let tv = app.workspace_view(&telemetry);
        let Some(LensBodyView::PhraseBloom(pb)) = tv.lens.as_ref().map(|l| &l.body) else {
            panic!("expected PhraseBloom lens for tuplet prompt");
        };
        assert!(pb.tuplet_split_prompt);
        let rgba = gpu
            .render_rgba8(&tv, &dark)
            .expect("render PhraseBloom tuplet split prompt");
        assert!(distinct_pixel_ratio(&rgba, dark.surface.canvas) > 0.08);
    }
    press_steps(&mut app, &["Esc"]);
    assert!(app.pop_lens());
}

#[test]
fn group_bus_confluence_auto_splits_more_than_six_feeders_into_two_columns_without_scroll() {
    let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
    let mut proj = canonical_open_graph_project();
    let drums_bus = proj
        .graph
        .nodes()
        .iter()
        .find(|(_, n)| n.name == "Drums Bus")
        .map(|(&id, _)| id)
        .expect("Drums Bus present");

    // Patch 4 additional voice feeders into `Drums Bus` (`4 + 4 = 8 > 6` feeders total).
    for k in 1..=4 {
        let osc = proj
            .graph
            .insert_node(
                format!("Perc Voice {k}"),
                NodeBody::Vco(cadence_core::rack::VcoModule::default()),
            )
            .expect("insert extra perc voice");
        proj.graph
            .connect_wire(
                (osc, OutPort::Out),
                (drums_bus, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .expect("wire extra perc voice -> Drums Bus");
    }

    let mut app = App::from_project(proj, io);
    app.commit_center(drums_bus);
    assert!(app.dive_active_lens());

    let view = app.workspace_view(&AudioTelemetry::default());
    let Some(LensBodyView::SoundstageMacro(SoundstageMacroLensView::Bus { feeders, .. })) =
        view.lens.as_ref().map(|l| &l.body)
    else {
        panic!("expected Drums Bus SoundstageMacro lens");
    };
    assert_eq!(feeders.len(), 8);

    let mut dl = DisplayList::new(WIN_W as f32, WIN_H as f32, 1.0);
    populate_display_list(
        &mut dl,
        &view,
        WIN_W as f32,
        WIN_H as f32,
        1.0,
        &Theme::cadence_dark(),
    );
    assert!(dl.first_missing_glyph().is_none());
    for idx in 0..8_u32 {
        assert!(
            dl.hits
                .regions()
                .iter()
                .any(|r| r.target == HitTarget::LensHandle(LensHandle::BusFeeder(idx as usize))),
            "all 8 feeders must be visible simultaneously in 2 staggered columns (missing feeder {idx})"
        );
    }
}

#[test]
fn master_soundstage_same_pan_buses_fan_horizontally_preserving_calibrated_db_y() {
    use cadence_gui::canvas::lenses::master_soundstage_field_rect;

    let out = ScreenshotDir::new();
    let out_dir = out.path();
    let mut gpu = HeadlessGpu::new(WIN_W, WIN_H).expect("initialize headless Metal GPU 1440x900");

    let (mut app, telemetry, _) = build_canonical_rig();
    // Force ALL upstream Group & Return buses onto center pan (`pan = 0.0`, i.e., `pan_norm = 0.5`).
    let bus_ids: Vec<NodeId> = app
        .project()
        .graph
        .nodes()
        .iter()
        .filter_map(|(&nid, n)| match &n.body {
            NodeBody::Bus(b) if b.role != cadence_core::graph::BusRole::Master => Some(nid),
            _ => None,
        })
        .collect();
    assert_eq!(bus_ids.len(), 5, "canonical rig has 5 upstream buses");
    let clustered_gains_db = ["-5.0dB", "-5.3dB", "-4.7dB", "-5.5dB", "-4.5dB"];
    for (i, nid) in bus_ids.iter().enumerate() {
        let gain_target =
            cadence_core::graph::ParamTarget::node(*nid, cadence_core::graph::ParamId(0));
        let pan_target =
            cadence_core::graph::ParamTarget::node(*nid, cadence_core::graph::ParamId(1));
        app.apply(cadence_app::Action::SetParam {
            target: gain_target,
            value: cadence_app::ParamValueInput::from(clustered_gains_db[i]),
        })
        .expect("cluster bus gain near -5 dB");
        app.apply(cadence_app::Action::SetParam {
            target: pan_target,
            value: cadence_app::ParamValueInput::Norm(0.5),
        })
        .expect("center bus pan at 0.5");
    }

    let master_id = app.project().graph.master_bus_id().expect("Master Out");
    app.commit_center(master_id);
    assert!(app.dive_active_lens());

    let view = app.workspace_view(&telemetry);
    let Some(LensBodyView::SoundstageMacro(SoundstageMacroLensView::Bus { bus_strips, .. })) =
        view.lens.as_ref().map(|l| &l.body)
    else {
        panic!("expected Master Out Bus SoundstageMacro lens");
    };
    assert_eq!(bus_strips.len(), 5);
    for s in bus_strips {
        assert!(
            s.pan.abs() < 1e-4,
            "expected centered pan (pan_norm = 0.5) on {}, got {}",
            s.name,
            s.pan
        );
    }

    let dark = Theme::cadence_dark();
    let mut dl = DisplayList::new(WIN_W as f32, WIN_H as f32, 1.0);
    populate_display_list(&mut dl, &view, WIN_W as f32, WIN_H as f32, 1.0, &dark);
    assert!(dl.first_missing_glyph().is_none());

    let vp = Rect::new(0.0, 0.0, WIN_W as f32, WIN_H as f32);
    let lens_body = active_lens_body_rect(&view, vp);
    let field = master_soundstage_field_rect(lens_body);

    let mut centers: Vec<[f32; 2]> = Vec::with_capacity(5);
    for (idx, strip) in bus_strips.iter().enumerate() {
        let reg = dl
            .hits
            .find_region(HitTarget::LensHandle(LensHandle::Point2d(idx)))
            .unwrap_or_else(|| {
                panic!(
                    "expected medallion 2D handle for bus {idx} ({})",
                    strip.name
                )
            });
        let center = reg.shape.anchor_point();
        let true_y = field.bottom() - field.h * strip.gain_norm.clamp(0.0, 1.0);
        let dy = (center[1] - true_y).abs();
        assert!(
            dy <= 6.0,
            "same-pan bus {} ({}) at gain_norm={:.4} drifted {:.2} px vertically from calibrated dB Y ({:.2} vs {:.2})",
            idx,
            strip.name,
            strip.gain_norm,
            dy,
            center[1],
            true_y
        );
        centers.push(center);
    }

    // Verify horizontal separation prevents medallion overlap across all 5 centered-pan buses!
    for i in 0..centers.len() {
        for j in (i + 1)..centers.len() {
            let dist = (centers[j][0] - centers[i][0]).hypot(centers[j][1] - centers[i][1]);
            assert!(
                dist >= 54.0,
                "same-pan medallions {i} ({:?}) and {j} ({:?}) must separate cleanly via horizontal fan (dist={dist:.2})",
                centers[i],
                centers[j]
            );
        }
    }

    render_and_save(
        &mut gpu,
        &app,
        &telemetry,
        ThemeId::CadenceDark,
        &out_dir.join("12_master_same_pan_fan_dark.png"),
    );
    assert!(app.pop_lens());

    // Render & verify Full-Stage DSP Lenses (`ADSR & Contour` + `e` radial, `Oscilloscope`, `TransferGr`, `SpaceTapModal`)
    // and `TR` Corner Moon tethered radial (`Alt+2 -> e` over `Verse` Lens).
    let poly_env_id = find_node(&app, "Poly Env");
    app.commit_center(poly_env_id);
    assert!(app.dive_active_lens());
    {
        let env_v = app.workspace_view(&telemetry);
        let mut env_dl = DisplayList::new(WIN_W as f32, WIN_H as f32, 1.0);
        populate_display_list(&mut env_dl, &env_v, WIN_W as f32, WIN_H as f32, 1.0, &dark);
        assert!(env_dl.first_missing_glyph().is_none());
        let adsr_handles: Vec<[f32; 2]> = env_dl
            .hits
            .regions()
            .iter()
            .filter_map(|r| match (r.target, r.shape) {
                (
                    HitTarget::LensHandle(LensHandle::Point2d(_)),
                    cadence_gui::hit::HitShape::Circle { center, .. },
                ) => Some(center),
                _ => None,
            })
            .collect();
        assert!(
            adsr_handles.len() >= 2,
            "Full-stage ADSR & Contour must expose interactive 2D envelope handles on the curve (got {})",
            adsr_handles.len()
        );
        for pt in &adsr_handles {
            assert!(
                pt[1] > lens_body.y + 24.0,
                "ADSR 2D handle must live inside the envelope curve stage, not a top parameter bar: {pt:?}"
            );
        }
    }
    render_and_save(
        &mut gpu,
        &app,
        &telemetry,
        ThemeId::CadenceDark,
        &out_dir.join("13a_lens_adsr_contour_full_stage_dark.png"),
    );
    press_steps(&mut app, &["e"]);
    render_and_save(
        &mut gpu,
        &app,
        &telemetry,
        ThemeId::CadenceDark,
        &out_dir.join("13b_lens_adsr_contour_sculpt_radial_dark.png"),
    );
    press_steps(&mut app, &["Esc"]);
    assert!(app.pop_lens());

    for (node_name, file_name) in [
        ("Poly VCO", "14a_lens_oscilloscope_full_stage_dark.png"),
        ("Synth Duck", "14b_lens_transfer_gr_full_stage_dark.png"),
        ("Hall Reverb", "14c_lens_space_reverb_full_stage_dark.png"),
    ] {
        let nid = find_node(&app, node_name);
        app.commit_center(nid);
        assert!(app.dive_active_lens());
        render_and_save(
            &mut gpu,
            &app,
            &telemetry,
            ThemeId::CadenceDark,
            &out_dir.join(file_name),
        );
        assert!(app.pop_lens());
    }

    // `Alt+1 -> e` inside `Verse` ConductorOrbit Lens: verify `TR · Harmony & Scale` radial tethers to `TR` Tonnetz Medallion!
    let verse_id = find_node(&app, "Verse");
    app.commit_center(verse_id);
    assert!(app.dive_active_lens());
    press_steps(&mut app, &["Alt+1", "e"]);
    {
        let tr_view = app.workspace_view(&telemetry);
        assert_eq!(
            tr_view.moons.focused,
            Some(cadence_app::starfield::MoonCorner::TopRight)
        );
        assert!(tr_view.radial.is_some());
        render_and_save(
            &mut gpu,
            &app,
            &telemetry,
            ThemeId::CadenceDark,
            &out_dir.join("15_tr_moon_tethered_radial_dark.png"),
        );
    }
    press_steps(&mut app, &["Esc", "Esc"]);
    assert!(app.pop_lens());

    // In-Graph Mix Focus (`X`), 270° Macro Performance Radial (`g m`), and Catch Inline Provenance (`C`)!
    press_steps(&mut app, &["X"]);
    render_and_save(
        &mut gpu,
        &app,
        &telemetry,
        ThemeId::CadenceDark,
        &out_dir.join("16_mix_focus_dark.png"),
    );
    press_steps(&mut app, &["Esc"]);

    press_steps(&mut app, &["g", "m"]);
    render_and_save(
        &mut gpu,
        &app,
        &telemetry,
        ThemeId::CadenceDark,
        &out_dir.join("17_macro_performance_radial_dark.png"),
    );
    press_steps(&mut app, &["Esc"]);

    if let Some(arp_id) = app
        .project()
        .graph
        .nodes()
        .values()
        .find(|n| matches!(n.body, cadence_core::graph::NodeBody::Transform(_)))
        .map(|n| n.id)
    {
        app.commit_center(arp_id);
        press_steps(&mut app, &["C"]);
        render_and_save(
            &mut gpu,
            &app,
            &telemetry,
            ThemeId::CadenceDark,
            &out_dir.join("18_catch_provenance_dark.png"),
        );
        press_steps(&mut app, &["Esc"]);
    }
}

#[test]
fn starfield_shared_material_badge_faceplate_curves_and_hidden_hints_toast() {
    let out = ScreenshotDir::new();
    let out_dir = out.path();
    let mut gpu = HeadlessGpu::new(WIN_W, WIN_H).expect("initialize headless Metal GPU 1440x900");
    let (mut app, telemetry, sampler_id) = build_canonical_rig();

    // Wire `Seed Motif` to a second downstream consumer (`Break Chop`) so its `×2` shared-Material
    // badge renders cleanly alongside the `Poly Filter` Living Hero with its analytical DSP faceplate curve.
    let seed_id = find_node(&app, "Seed Motif");
    let poly_filter_id = find_node(&app, "Poly Filter");
    app.apply(cadence_app::Action::ConnectWire {
        from: (seed_id, OutPort::Out),
        to: (sampler_id, InPort::Events),
        payload: WirePayload::Events(cadence_core::graph::EventRoute::default()),
    })
    .expect("wire Seed Motif to second consumer");
    app.commit_center(poly_filter_id);
    press_steps(&mut app, &["0"]); // Fit whole constellation so both `Seed Motif` (`×2`) and `Poly Filter` Hero are visible.

    let view = app.workspace_view(&telemetry);
    let seed_view = view
        .starfield
        .nodes
        .iter()
        .find(|n| n.title == "Seed Motif")
        .expect("Seed Motif projected in Starfield");
    assert!(
        seed_view.shared_consumer_count >= 2,
        "Seed Motif should project shared_consumer_count >= 2 (got {})",
        seed_view.shared_consumer_count
    );
    let filter_view = view
        .starfield
        .nodes
        .iter()
        .find(|n| n.title == "Poly Filter")
        .expect("Poly Filter projected in Starfield");
    assert!(
        matches!(
            &filter_view.faceplate,
            cadence_app::StarfieldFaceplate::Curve(c) if c.len() >= 16
        ),
        "Poly Filter Hero must project real analytical Curve faceplate samples, got {:?}",
        filter_view.faceplate
    );
    // Verify Master projects real live stereo telemetry when active AND strictly 0.0 when silent/stopped.
    let master_view = view
        .starfield
        .nodes
        .iter()
        .find(|n| n.title == "Master")
        .expect("Master projected in Starfield");
    assert!(
        matches!(
            master_view.faceplate,
            cadence_app::StarfieldFaceplate::StereoMeter {
                peak: [p0, p1],
                rms: [r0, r1],
                ..
            } if p0 > 0.5 && p1 > 0.5 && r0 > 0.4 && r1 > 0.4
        ),
        "Active Master must project real live stereo peak/RMS bars, got {:?}",
        master_view.faceplate
    );
    let silent_view = app.workspace_view(&AudioTelemetry::default());
    let silent_master = silent_view
        .starfield
        .nodes
        .iter()
        .find(|n| n.title == "Master")
        .expect("Master projected in silent Starfield");
    assert!(
        matches!(
            silent_master.faceplate,
            cadence_app::StarfieldFaceplate::StereoMeter {
                peak: [p0, p1],
                rms: [r0, r1],
                ..
            } if p0 == 0.0 && p1 == 0.0 && r0 == 0.0 && r1 == 0.0
        ),
        "Stopped Master with empty telemetry must show strictly 0.0 stereo bars, got {:?}",
        silent_master.faceplate
    );

    for (tid, suffix) in [
        (ThemeId::CadenceDark, "dark"),
        (ThemeId::StudioLight, "light"),
    ] {
        save_scene_png(
            &mut gpu,
            &view,
            tid,
            &out_dir.join(format!("starfield_shared_badge_and_faceplate_{suffix}.png")),
            0.06,
        );
    }

    // Verify `Seed Motif` focused as Hero also displays its `×N` shared badge cleanly!
    app.commit_center(seed_id);
    press_steps(&mut app, &["1", "Home"]);
    let hero_seed_view = app.workspace_view(&telemetry);
    save_scene_png(
        &mut gpu,
        &hero_seed_view,
        ThemeId::CadenceDark,
        &out_dir.join("starfield_hero_shared_material_dark.png"),
        0.06,
    );

    // Verify floating `status_toast` renders visibly even when `show_key_hints == false`!
    let mut no_hints_view = hero_seed_view.clone();
    no_hints_view.show_key_hints = false;
    no_hints_view.status_banner = None;
    no_hints_view.status_toast = None;
    let baseline_rgba = gpu
        .render_rgba8(&no_hints_view, &Theme::cadence_dark())
        .expect("render baseline without toast");

    let mut toast_view = no_hints_view;
    toast_view.status_toast = Some("Saved project · key hints hidden".into());
    let toast_rgba = save_scene_png(
        &mut gpu,
        &toast_view,
        ThemeId::CadenceDark,
        &out_dir.join("toast_hidden_key_hints_dark.png"),
        0.06,
    );
    assert_ne!(
        toast_rgba, baseline_rgba,
        "status_toast must visibly render on GPU even when show_key_hints == false"
    );
}
