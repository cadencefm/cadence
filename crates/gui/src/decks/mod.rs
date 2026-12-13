//! Deck dispatch and top-level `FrameView` -> `DisplayList` scene builder.
pub(crate) mod arrange;
pub(crate) mod bank;
pub(crate) mod cable_graph;
pub(crate) mod composition;
pub(crate) mod effect;
pub(crate) mod graph;
pub(crate) mod instrument;
pub(crate) mod macros;
pub(crate) mod material_rack;
pub(crate) mod midi;
pub(crate) mod mixer;
pub(crate) mod orbit;
pub(crate) mod output;
pub(crate) mod pattern;
pub(crate) mod sample;
mod sound_link;
pub(crate) mod take;
pub(crate) mod vis;

use crate::chrome::{
    deck_frame_header_rect_scaled, draw_footer, draw_header, draw_split_gutter,
    draw_tile_header_controls,
};
use crate::display::{DisplayList, Rect};
use crate::hit::{ChromeHit, HitTarget};
use crate::layout::compute_layout;
use crate::metrics::UiMetrics;
use crate::overlays::{draw_jam_hud, draw_lane_layer_hud, draw_overlay};
use crate::theme::Theme;
use cadence_app::view::{DeckView, FrameView, UiModeKind};

/// Populate an existing `DisplayList` for one `FrameView` in logical coordinates,
/// reusing its backing `Vec` capacities across frames.
///
/// Returns the frame-calibrated [`Theme`] matching `frame.chrome.ui_scale` and
/// `frame.chrome.font_family` so subsequent overlay or GPU render stages share the same scale.
pub fn populate_display_list(
    dl: &mut DisplayList,
    frame: &FrameView,
    logical_width: f32,
    logical_height: f32,
    scale_factor: f32,
    theme: &Theme,
) -> Theme {
    populate_display_list_animated(
        dl,
        frame,
        logical_width,
        logical_height,
        scale_factor,
        1.0,
        theme,
    )
}

/// Populate `dl` with explicit Capsule Radial bloom progress (`radial_bloom_t` in `[0.86, 1.0]`).
///
/// Returns the frame-calibrated [`Theme`] derived from `UiMetrics::for_family` for this viewport,
/// `frame.chrome.ui_scale`, and `frame.chrome.font_family`.
pub fn populate_display_list_animated(
    dl: &mut DisplayList,
    frame: &FrameView,
    logical_width: f32,
    logical_height: f32,
    scale_factor: f32,
    radial_bloom_t: f32,
    theme: &Theme,
) -> Theme {
    dl.reset(logical_width, logical_height, scale_factor);
    dl.hits.record_frame(frame, dl.scale);
    let viewport = Rect::new(0.0, 0.0, logical_width, logical_height);
    let ui = UiMetrics::for_family(viewport, frame.chrome.ui_scale, frame.chrome.font_family);
    let active_theme = theme.with_font_tokens(ui.font);
    let theme = &active_theme;
    dl.set_font_family(frame.chrome.font_family);
    let rects = compute_layout(frame, viewport);

    draw_header(dl, rects.header, &frame.chrome, theme);

    let mode = if frame.overlay.is_some() {
        UiModeKind::Overlay
    } else {
        frame.chrome.mode_kind
    };
    let can_close_tile = rects.decks.len() > 1;
    dl.tile_zoomed = frame.zoomed;
    for (idx, rect) in &rects.decks {
        let slot = &frame.decks[*idx];
        dl.push_hit_rect(
            *rect,
            HitTarget::Chrome(ChromeHit::DeckBody {
                tile: slot.id,
                kind: slot.kind,
            }),
        );
        dl.push_hit_rect(
            deck_frame_header_rect_scaled(*rect, frame.chrome.ui_scale),
            HitTarget::Chrome(ChromeHit::TileHeader(slot.id)),
        );
        match &slot.view {
            DeckView::Arrange(v) => arrange::draw_arrange_with_zoom_and_scroll(
                dl,
                *rect,
                v,
                slot.id,
                slot.show_form,
                v.vertical_zoom,
                v.lane_scroll,
                mode,
                theme,
            ),
            DeckView::Pattern(v) => pattern::draw_pattern_with_zoom_and_scroll(
                dl,
                *rect,
                v,
                slot.id,
                slot.pattern_v_zoom,
                slot.pattern_pitch_scroll,
                mode,
                theme,
            ),
            DeckView::Orbit(v) => orbit::draw_orbit(dl, *rect, v, mode, theme),
            DeckView::Sample(v) => {
                sample::draw_sample_with_zoom(dl, *rect, v, v.v_zoom, slot.focused, mode, theme)
            }
            DeckView::Bank(v) => bank::draw_bank(dl, *rect, v, slot.focused, mode, theme),
            DeckView::Mixer(v) => mixer::draw_mixer(dl, *rect, v, slot.focused, mode, theme),
            DeckView::Take(v) => take::draw_take_with_scroll(
                dl,
                *rect,
                v,
                frame.deck_zoom.take_bar_scroll,
                slot.focused,
                mode,
                theme,
            ),
            DeckView::Graph(v) => graph::draw_graph(dl, *rect, v, slot.focused, mode, theme),
            DeckView::Composition(v) => {
                composition::draw_composition(dl, *rect, v, slot.focused, mode, theme)
            }
            DeckView::Midi(v) => midi::draw_midi_with_scroll(
                dl,
                *rect,
                v,
                frame.deck_zoom.devices_scroll,
                slot.focused,
                mode,
                theme,
            ),
            DeckView::Macros(v) => macros::draw_macros(dl, *rect, v, slot.focused, mode, theme),
            DeckView::Rack(v) => instrument::draw_rack(dl, *rect, v, slot.focused, mode, theme),
            DeckView::Effect(v) => effect::draw_effect(dl, *rect, v, slot.focused, mode, theme),
            DeckView::Output(v) => output::draw_output(dl, *rect, v, slot.focused, mode, theme),
        }
        draw_tile_header_controls(
            dl,
            *rect,
            slot.id,
            slot.pinned,
            can_close_tile,
            frame.zoomed,
            theme,
        );
    }

    for gutter in &rects.gutters {
        draw_split_gutter(
            dl,
            gutter.visual_rect,
            gutter.hit_rect,
            gutter.split_id,
            gutter.axis,
            theme,
        );
    }

    draw_footer(dl, rects.footer, &frame.chrome, theme);

    if frame.jam_hud.is_some() || frame.lane_layer.is_some() || frame.overlay.is_some() {
        dl.begin_overlay();
        if let Some(jam) = &frame.jam_hud {
            draw_jam_hud(dl, viewport, rects.footer.h, jam, theme);
        }
        if let Some(layer) = &frame.lane_layer {
            let extra = if frame.jam_hud.is_some() { 132.0 } else { 0.0 };
            draw_lane_layer_hud(dl, viewport, rects.footer.h + extra, layer, theme);
        }
        if let Some(overlay) = &frame.overlay {
            let focused_deck_rect = rects
                .decks
                .iter()
                .find_map(|(idx, r)| frame.decks.get(*idx).filter(|s| s.focused).map(|_| *r));
            draw_overlay(
                dl,
                viewport,
                focused_deck_rect,
                overlay,
                &ui,
                radial_bloom_t,
                theme,
            );
        }
    }
    active_theme
}

/// Build a fresh GPU `DisplayList` for one `FrameView` in logical coordinates.
pub fn build_display_list(
    frame: &FrameView,
    logical_width: f32,
    logical_height: f32,
    scale_factor: f32,
    theme: &Theme,
) -> DisplayList {
    let mut dl = DisplayList::new(logical_width, logical_height, scale_factor);
    let _ = populate_display_list(
        &mut dl,
        frame,
        logical_width,
        logical_height,
        scale_factor,
        theme,
    );
    dl
}

#[cfg(test)]
mod tests {
    use super::build_display_list;
    use crate::hit::{
        ArrangeHit, BankHit, ChromeHit, DevicesHit, EffectHit, GraphHit, HitLayer, HitShape,
        HitTarget, MacroHit, MixerHit, OrbitHit, OverlayHit, PatternHit, RackHit, SampleHit,
    };
    use crate::theme::Theme;
    use cadence_app::layout::DeckKind;
    use cadence_app::view::{
        DeckView, DevicesTab, HelpTab, OverlayView, RackLensVisualView, RackTab,
    };
    use cadence_app::workflow::SoundChoice;
    use cadence_app::{App, BrowserEntryView, BrowserView, FileHubTab, GraphMode};
    use cadence_core::domain::{NoteGate, Velocity};
    use cadence_core::follow::FollowMode;
    use cadence_core::material::{
        Edit, Node, NodeBody, Project, TransformOp, ValuePoint, ValueUnit,
    };
    use cadence_core::mixer::{
        CompressorPatch, DriveMode, DrivePatch, EffectDevice, EffectKind, EqPatch, FilterPatch,
        LimiterPatch, OutParam, RackRef, RackRole,
    };
    use cadence_core::music::NoteEvent;
    use cadence_core::params::{ParamRef, ValueMode};
    use cadence_core::rack::{
        EnvModule, FilterMode, FilterModule, InPort, ModuleKind, OutModule, PatchCable, RackModule,
        RackPatch, RackZone, SampleLoopMode, VcoModule, VoiceSettings, Waveform,
    };
    use cadence_core::runtime::AudioSnapshot;
    use cadence_core::sampler::{
        write_wav_with_metadata, SampleLibrary, SampleMetadata, SampleSlice,
    };
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    const W: f32 = 1440.0;
    const H: f32 = 860.0;
    const STATUS: &str = "Test · 48 kHz";

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("cadence-gui-{label}-{}-{id}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("create temp test dir");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn build_dl(frame: &cadence_app::view::FrameView) -> crate::display::DisplayList {
        build_display_list(frame, W, H, 1.0, &Theme::cadence_dark())
    }

    fn has_text(dl: &crate::display::DisplayList, needle: &str) -> bool {
        dl.text_runs().any(|r| r.text.contains(needle))
    }

    fn assert_target_topmost(dl: &crate::display::DisplayList, target: HitTarget) {
        let entry = dl
            .hits()
            .find_target(target)
            .unwrap_or_else(|| panic!("expected hit target {target:?} to be emitted"));
        let anchor = entry.shape.anchor_point();
        let hit = dl
            .hits()
            .hit_test(anchor[0], anchor[1])
            .unwrap_or_else(|| panic!("no hit at anchor {anchor:?} for {target:?}"));
        assert_eq!(
            hit.target, target,
            "expected {target:?} to win at anchor {anchor:?}, got {:?}",
            hit.target
        );
    }

    fn write_synthetic_wav(path: &Path) {
        let sr = 44_100_u32;
        let frames = sr as usize;
        let mut left = vec![0.0_f32; frames];
        let mut right = vec![0.0_f32; frames];
        for i in 0..frames {
            let t = i as f32 / sr as f32;
            let env = (1.0 - (i as f32 / frames as f32)).max(0.15);
            let sig = (std::f32::consts::TAU * 220.0 * t).sin() * 0.45 * env;
            left[i] = sig;
            right[i] = sig * 0.9;
        }
        let meta = SampleMetadata {
            root_midi: 60,
            has_root: true,
            loop_mode: SampleLoopMode::Forward,
            loop_start: frames / 4,
            loop_end: (frames * 3) / 4,
            slices: vec![
                SampleSlice::new(frames / 8, Some("Hit 1".into())),
                SampleSlice::new(frames / 2, Some("Hit 2".into())),
            ],
            ..SampleMetadata::default()
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create sample parent");
        }
        write_wav_with_metadata(path, &left, Some(&right), sr, &meta).expect("write wav");
    }

    #[test]
    fn chrome_header_trail_and_deck_frames_emit_hit_targets() {
        let mut app =
            App::new_in_memory(Project::demo(), PathBuf::from("chrome_hits.json")).unwrap();
        let rack0 = app.document().project().voice_racks().next().unwrap().id;
        app.studio(cadence_app::StudioCommand::OpenRack(RackRef::Rack(rack0)))
            .unwrap();
        let snap = AudioSnapshot::default();
        let mut frame = app.frame_view(&snap, STATUS);
        frame.chrome.follow_mode = FollowMode::Active;
        frame.chrome.master_clipped = true;
        frame.chrome.recording_badge = Some("REC".into());
        frame.chrome.take_armed = true;
        frame.chrome.midi_recording = true;
        frame.chrome.audition_badge = Some("AUD".into());
        frame.chrome.active_macro_count = 2;
        frame.chrome.trail = vec!["Song".into(), "Lead".into(), "Rack".into()];

        let dl = build_dl(&frame);
        for target in [
            HitTarget::Chrome(ChromeHit::PlayToggle),
            HitTarget::Chrome(ChromeHit::FollowToggle),
            HitTarget::Chrome(ChromeHit::ClipClear),
            HitTarget::Chrome(ChromeHit::RecordBadge(DeckKind::Sample)),
            HitTarget::Chrome(ChromeHit::RecordBadge(DeckKind::Take)),
            HitTarget::Chrome(ChromeHit::RecordBadge(DeckKind::Midi)),
            HitTarget::Chrome(ChromeHit::AuditionBadge),
            HitTarget::Chrome(ChromeHit::MacroBadge),
            HitTarget::Chrome(ChromeHit::TrailCrumb(0)),
            HitTarget::Chrome(ChromeHit::TrailCrumb(1)),
            HitTarget::Chrome(ChromeHit::TrailCrumb(2)),
        ] {
            assert_target_topmost(&dl, target);
        }

        let first_slot = &frame.decks[0];
        let header_hit = HitTarget::Chrome(ChromeHit::TileHeader(first_slot.id));
        let body_hit = HitTarget::Chrome(ChromeHit::DeckBody {
            tile: first_slot.id,
            kind: first_slot.kind,
        });
        assert!(dl.hits().find_target(header_hit).is_some());
        assert!(dl.hits().find_target(body_hit).is_some());
        // TileHeader must sit above DeckBody in reverse painter's order.
        let header_entry = dl.hits().find_target(header_hit).unwrap();
        let pt = [header_entry.bounds.x + 8.0, header_entry.bounds.center()[1]];
        let stack = dl.hits().hit_test_all(pt[0], pt[1]);
        let header_pos = stack.iter().position(|e| e.target == header_hit).unwrap();
        let body_pos = stack.iter().position(|e| e.target == body_hit).unwrap();
        assert!(header_pos < body_pos);
    }

    #[test]
    fn arrange_deck_emits_hits_and_scales_vertical_zoom() {
        let mut app =
            App::new_in_memory(Project::demo(), PathBuf::from("arrange_hits.json")).unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let snap = AudioSnapshot::default();
        let mut frame = app.frame_view(&snap, STATUS);
        let dl_default = build_dl(&frame);

        assert!(dl_default
            .hits()
            .find_target(HitTarget::Arrange(ArrangeHit::Ruler))
            .is_some());
        assert!(dl_default
            .hits()
            .find_target(HitTarget::Arrange(ArrangeHit::TimelineBody))
            .is_some());
        assert!(dl_default
            .hits()
            .entries()
            .iter()
            .any(|e| matches!(e.target, HitTarget::Arrange(ArrangeHit::SectionBand { .. }))));

        let lane_header = *dl_default
            .hits()
            .entries()
            .iter()
            .find(|e| matches!(e.target, HitTarget::Arrange(ArrangeHit::LaneHeader { .. })))
            .expect("LaneHeader hit");
        let lane_mute = *dl_default
            .hits()
            .entries()
            .iter()
            .find(|e| matches!(e.target, HitTarget::Arrange(ArrangeHit::LaneMute { .. })))
            .expect("LaneMute hit");
        let lane_solo = *dl_default
            .hits()
            .entries()
            .iter()
            .find(|e| matches!(e.target, HitTarget::Arrange(ArrangeHit::LaneSolo { .. })))
            .expect("LaneSolo hit");
        assert_target_topmost(&dl_default, lane_mute.target);
        assert_target_topmost(&dl_default, lane_solo.target);

        let placement = *dl_default
            .hits()
            .entries()
            .iter()
            .find(|e| matches!(e.target, HitTarget::Arrange(ArrangeHit::Placement { .. })))
            .expect("Placement hit");
        let resize = *dl_default
            .hits()
            .entries()
            .iter()
            .find(|e| {
                matches!(
                    e.target,
                    HitTarget::Arrange(ArrangeHit::PlacementResizeRight { .. })
                )
            })
            .expect("PlacementResizeRight hit");
        assert_target_topmost(&dl_default, resize.target);
        // Left interior of placement resolves to Placement (winning over TimelineBody).
        let place_pt = [placement.bounds.x + 6.0, placement.bounds.center()[1]];
        assert_eq!(
            dl_default
                .hits()
                .hit_test(place_pt[0], place_pt[1])
                .map(|e| e.target),
            Some(placement.target)
        );
        assert!(!has_text(&dl_default, "V 180%"));

        // Vertical zoom scales lane row height cleanly and displays `V 180%`.
        for slot in &mut frame.decks {
            if let DeckView::Arrange(view) = &mut slot.view {
                view.vertical_zoom = 1.8;
            }
        }
        let dl_zoomed = build_dl(&frame);
        let zoomed_header = dl_zoomed
            .hits()
            .find_target(lane_header.target)
            .expect("zoomed LaneHeader");
        assert!(
            zoomed_header.bounds.h > lane_header.bounds.h + 4.0,
            "expected zoomed lane height {} > default {}",
            zoomed_header.bounds.h,
            lane_header.bounds.h
        );
        assert!(has_text(&dl_zoomed, "V 180%"));
    }

    #[test]
    fn pattern_deck_modes_emit_hits_and_scales_vertical_zoom() {
        let mut app =
            App::new_in_memory(Project::demo(), PathBuf::from("pattern_hits.json")).unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let snap = AudioSnapshot::default();

        // 1. Notes mode + vertical zoom
        let notes_id = app.document().project().max_id() + 1;
        app.author(cadence_app::MaterialEdit::Edit {
            edit: Edit::PutNode {
                node: Node::named(
                    notes_id,
                    "WideNotes",
                    NodeBody::Notes {
                        length_steps: 16,
                        events: vec![
                            NoteEvent::midi(0, 60)
                                .with_velocity(Velocity::new(0.85).unwrap())
                                .with_gate(NoteGate::new(3.0).unwrap()),
                            NoteEvent::midi(4, 67)
                                .with_velocity(Velocity::new(0.75).unwrap())
                                .with_gate(NoteGate::new(2.0).unwrap()),
                        ],
                    },
                ),
            },
        })
        .unwrap();
        app.view(cadence_app::ViewOp::SelectNode { node: notes_id })
            .unwrap();
        app.studio(cadence_app::StudioCommand::GoDeck(DeckKind::Pattern))
            .unwrap();
        let mut frame = app.frame_view(&snap, STATUS);
        let dl_notes = build_dl(&frame);

        assert!(dl_notes
            .hits()
            .find_target(HitTarget::Pattern(PatternHit::StepRuler))
            .is_some());
        assert!(dl_notes
            .hits()
            .find_target(HitTarget::Pattern(PatternHit::PianoRollBody))
            .is_some());
        let note_bar = *dl_notes
            .hits()
            .entries()
            .iter()
            .find(|e| matches!(e.target, HitTarget::Pattern(PatternHit::NoteBar { .. })))
            .expect("NoteBar hit");
        let note_resize = *dl_notes
            .hits()
            .entries()
            .iter()
            .find(|e| {
                matches!(
                    e.target,
                    HitTarget::Pattern(PatternHit::NoteResizeRight { .. })
                )
            })
            .expect("NoteResizeRight hit");
        let vel_stem = *dl_notes
            .hits()
            .entries()
            .iter()
            .find(|e| {
                matches!(
                    e.target,
                    HitTarget::Pattern(PatternHit::VelocityStem { .. })
                )
            })
            .expect("VelocityStem hit");
        assert_target_topmost(&dl_notes, note_resize.target);
        assert_target_topmost(&dl_notes, vel_stem.target);
        let bar_pt = [note_bar.bounds.x + 4.0, note_bar.bounds.center()[1]];
        assert_eq!(
            dl_notes
                .hits()
                .hit_test(bar_pt[0], bar_pt[1])
                .map(|e| e.target),
            Some(note_bar.target)
        );
        assert!(!has_text(&dl_notes, "V 175%"));

        frame.deck_zoom.pattern_v = 1.75;
        for slot in &mut frame.decks {
            if slot.kind == DeckKind::Pattern {
                slot.pattern_v_zoom = 1.75;
            }
        }
        let dl_zoomed = build_dl(&frame);
        let zoomed_bar = dl_zoomed
            .hits()
            .find_target(note_bar.target)
            .expect("zoomed NoteBar");
        assert!(
            zoomed_bar.bounds.h > note_bar.bounds.h + 1.0,
            "expected zoomed note row height {} > default {}",
            zoomed_bar.bounds.h,
            note_bar.bounds.h
        );
        assert!(has_text(&dl_zoomed, "V 175%"));

        // 2. Rhythm mode
        let rhythm_id = app.document().project().max_id() + 1;
        app.author(cadence_app::MaterialEdit::Edit {
            edit: Edit::PutNode {
                node: Node::named(
                    rhythm_id,
                    "FourFloor",
                    NodeBody::Rhythm {
                        steps: (0..16).map(|i| i % 4 == 0).collect(),
                    },
                ),
            },
        })
        .unwrap();
        app.view(cadence_app::ViewOp::SelectNode { node: rhythm_id })
            .unwrap();
        let dl_rhythm = build_dl(&app.frame_view(&snap, STATUS));
        assert_target_topmost(
            &dl_rhythm,
            HitTarget::Pattern(PatternHit::RhythmPad { step: 0 }),
        );

        // 3. Values mode
        let values_id = app.document().project().max_id() + 1;
        app.author(cadence_app::MaterialEdit::Edit {
            edit: Edit::PutNode {
                node: Node::named(
                    values_id,
                    "FilterEnv",
                    NodeBody::Values {
                        unit: ValueUnit::Normalized,
                        period: 16,
                        mode: ValueMode::Ramp,
                        points: vec![
                            ValuePoint {
                                step: 0,
                                value: 0.2,
                            },
                            ValuePoint {
                                step: 8,
                                value: 0.85,
                            },
                        ],
                    },
                ),
            },
        })
        .unwrap();
        app.view(cadence_app::ViewOp::SelectNode { node: values_id })
            .unwrap();
        let dl_values = build_dl(&app.frame_view(&snap, STATUS));
        assert!(dl_values
            .hits()
            .find_target(HitTarget::Pattern(PatternHit::ValueCanvas))
            .is_some());
        let vp = dl_values
            .hits()
            .find_target(HitTarget::Pattern(PatternHit::ValuePoint { index: 8 }))
            .expect("ValuePoint hit");
        assert!(matches!(vp.shape, HitShape::Circle { .. }));
        assert_target_topmost(&dl_values, vp.target);

        // 4. Transform sources strip
        let xform_id = app.document().project().max_id() + 1;
        app.author(cadence_app::MaterialEdit::Edit {
            edit: Edit::PutNode {
                node: Node::named(
                    xform_id,
                    "OctaveUp",
                    NodeBody::Apply {
                        op: TransformOp::Transpose { semitones: 12 },
                        bypassed: false,
                        main: notes_id,
                        side: Vec::new(),
                    },
                ),
            },
        })
        .unwrap();
        app.view(cadence_app::ViewOp::SelectNode { node: xform_id })
            .unwrap();
        let dl_xform = build_dl(&app.frame_view(&snap, STATUS));
        assert_target_topmost(
            &dl_xform,
            HitTarget::Pattern(PatternHit::SourceChip { node_id: notes_id }),
        );
    }

    #[test]
    fn rack_panel_patchbay_and_zones_emit_hits() {
        let mut project = Project::demo();
        let rack = RackPatch {
            zones: vec![
                RackZone {
                    id: 1,
                    name: "Low".into(),
                    low_midi: 24,
                    high_midi: 59,
                    root_midi: 48,
                    low_vel: 0.0,
                    high_vel: 1.0,
                    gain_db: 0.0,
                    pan: 0.0,
                    choke_group: None,
                    muted: false,
                    solo: false,
                    voice: VoiceSettings::default(),
                    modules: vec![
                        RackModule::new(
                            1,
                            "VCO",
                            ModuleKind::Vco(VcoModule {
                                waveform: Waveform::Saw,
                                ..VcoModule::default()
                            }),
                        ),
                        RackModule::new(
                            2,
                            "Filter",
                            ModuleKind::Filter(FilterModule {
                                mode: FilterMode::LowPass,
                                cutoff_hz: 1200.0,
                                resonance: 0.45,
                                ..FilterModule::default()
                            }),
                        ),
                        RackModule::new(3, "AmpEnv", ModuleKind::Env(EnvModule::default())),
                        RackModule::new(4, "Out", ModuleKind::Out(OutModule::default())),
                    ],
                    cables: vec![
                        PatchCable::new(1, 1, 2, InPort::In, 1.0),
                        PatchCable::new(2, 2, 4, InPort::In, 1.0),
                        PatchCable::new(3, 3, 2, InPort::Cv, 0.5),
                    ],
                },
                RackZone {
                    id: 2,
                    name: "High".into(),
                    low_midi: 60,
                    high_midi: 96,
                    root_midi: 72,
                    low_vel: 0.0,
                    high_vel: 1.0,
                    gain_db: 0.0,
                    pan: 0.0,
                    choke_group: None,
                    muted: false,
                    solo: false,
                    voice: VoiceSettings::default(),
                    modules: vec![
                        RackModule::new(1, "VCO", ModuleKind::Vco(VcoModule::default())),
                        RackModule::new(2, "Out", ModuleKind::Out(OutModule::default())),
                    ],
                    cables: vec![PatchCable::new(1, 1, 2, InPort::In, 1.0)],
                },
            ],
            kit_name: String::new(),
            gain_db: 0.0,
            pan: 0.0,
            tune_semitones: 0.0,
            cutoff_hz: 18_500.0,
            resonance: 0.0,
            panel_pins: Vec::new(),
        };
        let rack_id = project.voice_racks().next().unwrap().id;
        *project
            .rack_mut(rack_id)
            .unwrap()
            .voice_patch_mut()
            .unwrap() = rack;

        let mut app = App::new_in_memory(project, PathBuf::from("rack_hits.json")).unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        app.studio(cadence_app::StudioCommand::OpenRack(RackRef::Rack(rack_id)))
            .unwrap();
        let snap = AudioSnapshot::default();

        // Panel tab: tabs, module pills, control rows, filter cutoff handle, env breakpoints.
        app.studio(cadence_app::StudioCommand::SetRackTab(RackTab::Panel))
            .unwrap();
        let init_frame = app.frame_view(&snap, STATUS);
        let rack_view = init_frame
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Rack(inst) => match &inst.visual {
                    RackLensVisualView::Voice(r) => Some(r.as_ref()),
                    RackLensVisualView::Bus(_) | RackLensVisualView::Missing => None,
                },
                _ => None,
            })
            .expect("VoiceRackView");
        let filter_slot = rack_view
            .modules
            .iter()
            .position(|m| m.module_id == Some(2))
            .expect("Filter slot");
        let env_slot = rack_view
            .modules
            .iter()
            .position(|m| m.module_id == Some(3))
            .expect("Env slot");

        app.view(cadence_app::Cursor::Panel(filter_slot)).unwrap();
        let dl_filter = build_dl(&app.frame_view(&snap, STATUS));
        for tab in [RackTab::Panel, RackTab::Patchbay, RackTab::Zones] {
            assert_target_topmost(&dl_filter, HitTarget::Rack(RackHit::Tab(tab)));
        }
        assert_target_topmost(&dl_filter, HitTarget::Rack(RackHit::ModulePill(0)));
        assert_target_topmost(&dl_filter, HitTarget::Rack(RackHit::ControlRow(0)));
        let filter_handle = *dl_filter
            .hits()
            .entries()
            .iter()
            .find(|e| matches!(e.target, HitTarget::Rack(RackHit::FilterHandle { .. })))
            .expect("Rack FilterHandle");
        assert!(matches!(filter_handle.shape, HitShape::Circle { .. }));
        assert_target_topmost(&dl_filter, filter_handle.target);

        app.view(cadence_app::Cursor::Panel(env_slot)).unwrap();
        let dl_env = build_dl(&app.frame_view(&snap, STATUS));
        let env_pt = *dl_env
            .hits()
            .entries()
            .iter()
            .find(|e| {
                matches!(
                    e.target,
                    HitTarget::Rack(RackHit::EnvPoint { stage: 0, .. })
                )
            })
            .expect("Rack EnvPoint(0)");
        assert!(matches!(env_pt.shape, HitShape::Circle { .. }));
        assert_target_topmost(&dl_env, env_pt.target);

        // Patchbay tab: nodes, ports winning over node edge, analytical CubicBezier cables.
        app.studio(cadence_app::StudioCommand::SetRackTab(RackTab::Patchbay))
            .unwrap();
        let dl_patch = build_dl(&app.frame_view(&snap, STATUS));
        let node_hit = *dl_patch
            .hits()
            .entries()
            .iter()
            .find(|e| {
                matches!(
                    e.target,
                    HitTarget::Rack(RackHit::PatchbayNode { module_id: 2, .. })
                )
            })
            .expect("PatchbayNode(2)");
        assert_target_topmost(&dl_patch, node_hit.target);
        assert_target_topmost(
            &dl_patch,
            HitTarget::Rack(RackHit::PatchbayPort {
                module_id: 2,
                is_output: false,
                port_index: Some(0),
            }),
        );
        assert_target_topmost(
            &dl_patch,
            HitTarget::Rack(RackHit::PatchbayPort {
                module_id: 1,
                is_output: true,
                port_index: None,
            }),
        );
        let cable_hit = dl_patch
            .hits()
            .find_target(HitTarget::Rack(RackHit::PatchbayCable { cable_id: 1 }))
            .expect("PatchbayCable(1)");
        assert!(matches!(cable_hit.shape, HitShape::CubicBezier { .. }));
        let mid = cable_hit.shape.anchor_point();
        assert!(
            dl_patch
                .hits()
                .hit_test_all(mid[0], mid[1])
                .iter()
                .any(|e| e.target == cable_hit.target),
            "PatchbayCable must hit along its analytical Bezier midpoint"
        );

        // Zones tab: zone pills, zone blocks, and zone controls.
        app.studio(cadence_app::StudioCommand::SetRackTab(RackTab::Zones))
            .unwrap();
        let dl_zones = build_dl(&app.frame_view(&snap, STATUS));
        assert_target_topmost(&dl_zones, HitTarget::Rack(RackHit::ZonePill(0)));
        assert_target_topmost(
            &dl_zones,
            HitTarget::Rack(RackHit::ZoneBlock { zone_id: 1 }),
        );
        assert_target_topmost(
            &dl_zones,
            HitTarget::Rack(RackHit::ZoneBlock { zone_id: 2 }),
        );
        assert_target_topmost(&dl_zones, HitTarget::Rack(RackHit::ControlRow(0)));
    }

    #[test]
    fn effect_decks_emit_bypass_controls_and_visualizer_handles() {
        let mut project = Project::demo();
        let base = project.max_id() + 1;
        let filter_id = base;
        let eq_id = base + 1;
        let comp_id = base + 2;
        let limiter_id = base + 3;
        let drive_id = base + 4;
        project.master.chain = vec![
            EffectDevice {
                id: filter_id,
                name: "Filter".into(),
                bypassed: false,
                kind: EffectKind::Filter(FilterPatch::default()),
            },
            EffectDevice {
                id: eq_id,
                name: "EQ".into(),
                bypassed: false,
                kind: EffectKind::Eq(EqPatch {
                    hpf_hz: 60.0,
                    low_db: 2.0,
                    mid_db: 3.0,
                    mid_hz: 1800.0,
                    mid_q: 1.5,
                    high_db: 2.5,
                }),
            },
            EffectDevice {
                id: comp_id,
                name: "Comp".into(),
                bypassed: false,
                kind: EffectKind::Compressor(CompressorPatch::default()),
            },
            EffectDevice {
                id: limiter_id,
                name: "Limiter".into(),
                bypassed: false,
                kind: EffectKind::Limiter(LimiterPatch::default()),
            },
        ];
        project.racks[0].chain = vec![EffectDevice {
            id: drive_id,
            name: "Drive".into(),
            bypassed: false,
            kind: EffectKind::Drive(DrivePatch {
                mode: DriveMode::Tape,
                drive: 0.6,
                ..DrivePatch::default()
            }),
        }];
        let mut app = App::new_in_memory(project, PathBuf::from("effect_hits.json")).unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let snap = AudioSnapshot::default();

        // Filter
        app.studio(cadence_app::StudioCommand::OpenEffect(filter_id))
            .unwrap();
        let dl = build_dl(&app.frame_view(&snap, STATUS));
        assert_target_topmost(&dl, HitTarget::Effect(EffectHit::BypassToggle));
        assert_target_topmost(&dl, HitTarget::Effect(EffectHit::ControlRow(0)));
        assert_target_topmost(&dl, HitTarget::Effect(EffectHit::FilterCutoffHandle));

        // EQ (all 4 band handles)
        app.studio(cadence_app::StudioCommand::OpenEffect(eq_id))
            .unwrap();
        let dl = build_dl(&app.frame_view(&snap, STATUS));
        assert_target_topmost(&dl, HitTarget::Effect(EffectHit::BypassToggle));
        for band in [
            crate::hit::EqBandKind::Hpf,
            crate::hit::EqBandKind::Low,
            crate::hit::EqBandKind::Mid,
            crate::hit::EqBandKind::High,
        ] {
            assert_target_topmost(&dl, HitTarget::Effect(EffectHit::EqBandHandle(band)));
        }

        // Compressor & Limiter
        for id in [comp_id, limiter_id] {
            app.studio(cadence_app::StudioCommand::OpenEffect(id))
                .unwrap();
            let dl = build_dl(&app.frame_view(&snap, STATUS));
            assert_target_topmost(&dl, HitTarget::Effect(EffectHit::DynamicsThresholdHandle));
        }

        // Drive
        app.studio(cadence_app::StudioCommand::OpenEffect(drive_id))
            .unwrap();
        let dl = build_dl(&app.frame_view(&snap, STATUS));
        assert_target_topmost(&dl, HitTarget::Effect(EffectHit::DriveHandle));
    }

    #[test]
    fn mixer_deck_emits_strip_fader_pan_toggles_and_detail_rows() {
        let mut app =
            App::new_in_memory(Project::demo(), PathBuf::from("mixer_hits.json")).unwrap();
        app.studio(cadence_app::StudioCommand::GoDeck(DeckKind::Mixer))
            .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let snap = AudioSnapshot::default();
        let dl = build_dl(&app.frame_view(&snap, STATUS));

        let ch0 = RackRef::Rack(app.document().project().racks[0].id);
        assert!(dl
            .hits()
            .find_target(HitTarget::Mixer(MixerHit::Strip(ch0)))
            .is_some());
        assert_target_topmost(&dl, HitTarget::Mixer(MixerHit::Fader(ch0)));
        assert_target_topmost(&dl, HitTarget::Mixer(MixerHit::Pan(ch0)));
        assert_target_topmost(&dl, HitTarget::Mixer(MixerHit::Mute(ch0)));
        assert_target_topmost(&dl, HitTarget::Mixer(MixerHit::Solo(ch0)));

        let detail = *dl
            .hits()
            .entries()
            .iter()
            .find(|e| matches!(e.target, HitTarget::Mixer(MixerHit::DetailRow { .. })))
            .expect("Mixer DetailRow hit");
        assert_target_topmost(&dl, detail.target);
    }

    #[test]
    fn sample_deck_emits_canvas_handles_slices_toolbar_and_vertical_zoom() {
        let tmp = TempDirGuard::new("sample-hits");
        let root = std::fs::canonicalize(tmp.path()).unwrap();
        let save_path = root.join("project.json");
        let wav_path = root.join("samples/loop.wav");
        write_synthetic_wav(&wav_path);

        let lib = SampleLibrary::from_roots_only(&[root.join("samples")], Some(&save_path));
        let io = std::sync::Arc::new(cadence_app::MemoryHostIo::new(&root));
        io.insert_file(&wav_path, std::fs::read(&wav_path).unwrap());
        let mut app = App::with_host_io(
            Project::demo(),
            cadence_core::mixer::LiveFlags::default(),
            cadence_app::DocumentPath::Opened(save_path),
            lib,
            io,
        )
        .unwrap();
        app.author(cadence_app::RackOp::CreateRack {
            name: "Break".into(),
            role: RackRole::Voice,
            sound: Some(SoundChoice::Sampler {
                path: Some("samples/loop.wav".into()),
                label: Some("loop".into()),
            }),
        })
        .unwrap();
        let rack_id = app
            .document()
            .project()
            .racks
            .iter()
            .find(|r| r.name == "Break")
            .unwrap()
            .id;
        app.studio(cadence_app::StudioCommand::OpenRack(RackRef::Rack(rack_id)))
            .unwrap();
        app.studio(cadence_app::StudioCommand::GoDeck(
            cadence_app::layout::DeckKind::Sample,
        ))
        .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }

        let snap = AudioSnapshot::default();
        let frame = app.frame_view(&snap, STATUS);
        let dl_default = build_dl(&frame);

        assert!(dl_default
            .hits()
            .find_target(HitTarget::Sample(SampleHit::WaveformCanvas))
            .is_some());
        assert_target_topmost(&dl_default, HitTarget::Sample(SampleHit::MinimapCanvas));
        for target in [
            HitTarget::Sample(SampleHit::CropStart),
            HitTarget::Sample(SampleHit::CropEnd),
            HitTarget::Sample(SampleHit::LoopStart),
            HitTarget::Sample(SampleHit::LoopEnd),
            HitTarget::Sample(SampleHit::SliceFlag(0)),
            HitTarget::Sample(SampleHit::ToolbarField(0)),
        ] {
            assert_target_topmost(&dl_default, target);
        }
        assert!(!has_text(&dl_default, "V 2.5×"));

        app.view(cadence_app::pointer::ViewportOp::ZoomDeckVertical {
            target: cadence_app::pointer::ViewportTarget::active(DeckKind::Sample),
            factor: 2.5,
        })
        .unwrap();
        let dl_zoomed = build_dl(&app.frame_view(&snap, STATUS));
        assert!(has_text(&dl_zoomed, "V 2.5×"));
    }

    #[test]
    fn bank_macros_devices_and_object_decks_emit_hits() {
        let mut app =
            App::new_in_memory(Project::demo(), PathBuf::from("misc_deck_hits.json")).unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let snap = AudioSnapshot::default();

        // Bank (dual-live Sections + Launch + Material)
        app.studio(cadence_app::StudioCommand::GoDeck(DeckKind::Bank))
            .unwrap();
        let dl_bank = build_dl(&app.frame_view(&snap, STATUS));
        assert!(dl_bank
            .hits()
            .entries()
            .iter()
            .any(|e| matches!(e.target, HitTarget::Bank(BankHit::SectionPill(_)))));
        let slot_hit = *dl_bank
            .hits()
            .entries()
            .iter()
            .find(|e| matches!(e.target, HitTarget::Bank(BankHit::LaunchSlot { .. })))
            .expect("Bank LaunchSlot");
        assert_target_topmost(&dl_bank, slot_hit.target);

        let mat_row = *dl_bank
            .hits()
            .entries()
            .iter()
            .find(|e| matches!(e.target, HitTarget::Bank(BankHit::MaterialRow(_))))
            .expect("Bank MaterialRow");
        assert_target_topmost(&dl_bank, mat_row.target);

        // Macros
        let ch0 = RackRef::Rack(app.document().project().racks[0].id);
        app.author(cadence_app::ParamOp::BindMacro {
            index: 0,
            target: ParamRef::Out {
                rack: ch0,
                param: OutParam::Gain,
            },
            min: 0.1,
            max: 0.9,
        })
        .unwrap();
        app.studio(cadence_app::StudioCommand::GoDeck(DeckKind::Macros))
            .unwrap();
        let dl_macros = build_dl(&app.frame_view(&snap, STATUS));
        assert_target_topmost(&dl_macros, HitTarget::Macros(MacroHit::Dial(0)));
        assert_target_topmost(
            &dl_macros,
            HitTarget::Macros(MacroHit::BindingRow {
                macro_index: 0,
                binding_index: 0,
            }),
        );

        // Devices (Audio + MIDI)
        app.studio(cadence_app::StudioCommand::GoDevices(DevicesTab::Audio))
            .unwrap();
        let dl_audio = build_dl(&app.frame_view(&snap, STATUS));
        assert_target_topmost(
            &dl_audio,
            HitTarget::Devices(DevicesHit::Tab(DevicesTab::Audio)),
        );
        assert_target_topmost(
            &dl_audio,
            HitTarget::Devices(DevicesHit::Tab(DevicesTab::Midi)),
        );
        assert_target_topmost(&dl_audio, HitTarget::Devices(DevicesHit::Row(0)));

        app.studio(cadence_app::StudioCommand::GoDevices(DevicesTab::Midi))
            .unwrap();
        let dl_midi = build_dl(&app.frame_view(&snap, STATUS));
        assert_target_topmost(
            &dl_midi,
            HitTarget::Devices(DevicesHit::Tab(DevicesTab::Midi)),
        );
        assert!(dl_midi
            .hits()
            .entries()
            .iter()
            .any(|e| matches!(e.target, HitTarget::Devices(DevicesHit::Row(_)))));

        // Orbit Lens (opened by activating a Section)
        let inst0 = app.document().project().instances[0].id;
        app.pointer_score(cadence_app::pointer::ScoreOp::OpenOrbitLens {
            instance_id: Some(inst0),
        })
        .unwrap();
        let dl_orbit = build_dl(&app.frame_view(&snap, STATUS));
        assert!(dl_orbit
            .hits()
            .entries()
            .iter()
            .any(|e| matches!(e.target, HitTarget::Orbit(OrbitHit::PhaseHandle { .. }))));
    }

    #[test]
    fn signal_and_composition_graphs_emit_hits_and_scale_zoom() {
        use cadence_app::pointer::{ViewportOp, ViewportTarget};

        let mut app =
            App::new_in_memory(Project::demo(), PathBuf::from("graph_hits.json")).unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let snap = AudioSnapshot::default();

        // Signal Graph
        app.studio(cadence_app::StudioCommand::GoDeck(DeckKind::Graph))
            .unwrap();
        app.studio(cadence_app::StudioCommand::SetGraphMode(GraphMode::Signal))
            .unwrap();
        let frame = app.frame_view(&snap, STATUS);
        let dl_sig = build_dl(&frame);
        assert!(dl_sig
            .hits()
            .find_target(HitTarget::Graph(GraphHit::Canvas))
            .is_some());
        let sig_node = *dl_sig
            .hits()
            .entries()
            .iter()
            .find(|e| matches!(e.target, HitTarget::Graph(GraphHit::SignalNode { .. })))
            .expect("SignalNode hit");
        assert_target_topmost(&dl_sig, sig_node.target);
        let sig_cable = *dl_sig
            .hits()
            .entries()
            .iter()
            .find(|e| matches!(e.target, HitTarget::Graph(GraphHit::SignalCable(_))))
            .expect("SignalCable hit");
        assert!(matches!(sig_cable.shape, HitShape::CubicBezier { .. }));
        assert!(!has_text(&dl_sig, "H 160%"));

        let zoom_graph = |app: &mut App, horizontal, vertical| {
            let target = ViewportTarget::active(DeckKind::Graph);
            app.view(ViewportOp::ZoomDeckHorizontal {
                target,
                factor: horizontal,
                anchor: None,
            })
            .unwrap();
            app.view(ViewportOp::ZoomDeckVertical {
                target,
                factor: vertical,
            })
            .unwrap();
        };
        zoom_graph(&mut app, 1.6, 1.5);
        let frame = app.frame_view(&snap, STATUS);
        let dl_sig_zoomed = build_dl(&frame);
        let zoomed_node = dl_sig_zoomed
            .hits()
            .find_target(sig_node.target)
            .expect("zoomed SignalNode");
        assert!(
            zoomed_node.bounds.w > sig_node.bounds.w + 2.0
                || zoomed_node.bounds.h > sig_node.bounds.h + 2.0,
            "expected zoomed graph node {:?} to scale over default {:?}",
            zoomed_node.bounds,
            sig_node.bounds
        );
        assert!(has_text(&dl_sig_zoomed, "H 160%"));
        assert!(has_text(&dl_sig_zoomed, "V 150%"));

        // Composition Graph
        app.studio(cadence_app::StudioCommand::SetGraphMode(
            GraphMode::Composition,
        ))
        .unwrap();
        let comp_frame = app.frame_view(&snap, STATUS);
        let dl_comp = build_dl(&comp_frame);
        assert!(dl_comp
            .hits()
            .find_target(HitTarget::Graph(GraphHit::Canvas))
            .is_some());
        let comp_node = *dl_comp
            .hits()
            .entries()
            .iter()
            .find(|e| matches!(e.target, HitTarget::Graph(GraphHit::CompNode { .. })))
            .expect("CompNode hit");
        assert_target_topmost(&dl_comp, comp_node.target);

        zoom_graph(&mut app, 1.5, 1.4);
        let comp_frame = app.frame_view(&snap, STATUS);
        let dl_comp_zoomed = build_dl(&comp_frame);
        assert!(has_text(&dl_comp_zoomed, "H 150%"));
        assert!(has_text(&dl_comp_zoomed, "V 140%"));
    }

    #[test]
    fn overlays_absorb_base_clicks_and_emit_tabs_search_rows_and_actions() {
        let mut app =
            App::new_in_memory(Project::demo(), PathBuf::from("overlay_hits.json")).unwrap();
        let snap = AudioSnapshot::default();

        // 1. Palette
        app.studio(cadence_app::StudioCommand::OpenPalette).unwrap();
        let dl = build_dl(&app.frame_view(&snap, STATUS));
        let outer_hit = dl.hits().hit_test(12.0, 200.0).expect("backdrop hit");
        assert_eq!(outer_hit.layer, HitLayer::Overlay);
        assert_eq!(outer_hit.target, HitTarget::Overlay(OverlayHit::Backdrop));
        assert!(dl
            .hits()
            .find_target(HitTarget::Overlay(OverlayHit::Card))
            .is_some());
        assert_target_topmost(&dl, HitTarget::Overlay(OverlayHit::Search));
        assert_target_topmost(&dl, HitTarget::Overlay(OverlayHit::Row(0)));

        // 2. FileHub (backdrop + tabs + binding-derived action pill + rows)
        app.studio(cadence_app::StudioCommand::FileHub(
            cadence_app::FileHubTarget::Tab(FileHubTab::Quick),
        ))
        .unwrap();
        let file_hub_frame = app.frame_view(&snap, STATUS);
        let Some(OverlayView::FileHub(hub)) = &file_hub_frame.overlay else {
            panic!("expected FileHub overlay");
        };
        assert_eq!(hub.actions.len(), 1);
        assert_eq!(hub.actions[0].label, "Native Finder");
        assert_eq!(hub.actions[0].shortcut, "F");
        let dl = build_dl(&file_hub_frame);
        assert_eq!(
            dl.hits().hit_test(12.0, 200.0).map(|e| e.target),
            Some(HitTarget::Overlay(OverlayHit::Backdrop))
        );
        assert_target_topmost(&dl, HitTarget::Overlay(OverlayHit::Tab(0)));
        assert_target_topmost(&dl, HitTarget::Overlay(OverlayHit::ActionButton(0)));
        assert!(has_text(&dl, "Native Finder · F"));
        assert_target_topmost(&dl, HitTarget::Overlay(OverlayHit::Row(0)));

        // 3. Help
        app.studio(cadence_app::StudioCommand::OpenHelp {
            tab: Some(HelpTab::All),
            scroll: 0,
        })
        .unwrap();
        let dl = build_dl(&app.frame_view(&snap, STATUS));
        assert_eq!(
            dl.hits().hit_test(12.0, 200.0).map(|e| e.target),
            Some(HitTarget::Overlay(OverlayHit::Backdrop))
        );
        assert_target_topmost(&dl, HitTarget::Overlay(OverlayHit::Tab(0)));
        assert_target_topmost(&dl, HitTarget::Overlay(OverlayHit::Row(0)));

        // 4. Settings
        app.studio(cadence_app::StudioCommand::OpenSettings)
            .unwrap();
        let dl = build_dl(&app.frame_view(&snap, STATUS));
        assert_eq!(
            dl.hits().hit_test(12.0, 200.0).map(|e| e.target),
            Some(HitTarget::Overlay(OverlayHit::Backdrop))
        );
        assert_target_topmost(&dl, HitTarget::Overlay(OverlayHit::Row(0)));

        // 5. PresetBrowser
        let rack0 = app.document().project().voice_racks().next().unwrap().id;
        app.studio(cadence_app::StudioCommand::OpenRack(RackRef::Rack(rack0)))
            .unwrap();
        app.studio(cadence_app::StudioCommand::BrowsePresets(
            app.editor()
                .workspace()
                .active_voice_rack(app.document().project()),
        ))
        .unwrap();
        let dl = build_dl(&app.frame_view(&snap, STATUS));
        assert_eq!(
            dl.hits().hit_test(12.0, 200.0).map(|e| e.target),
            Some(HitTarget::Overlay(OverlayHit::Backdrop))
        );
        assert_target_topmost(&dl, HitTarget::Overlay(OverlayHit::Tab(0)));
        assert_target_topmost(&dl, HitTarget::Overlay(OverlayHit::Search));
        assert_target_topmost(&dl, HitTarget::Overlay(OverlayHit::Row(0)));

        // 6. Confirm dialog (backdrop + card + ordered Save/Discard/Cancel action pills with shortcuts)
        app.author(cadence_app::MaterialEdit::Edit {
            edit: Edit::SetTempo { bpm: 128.0 },
        })
        .unwrap();
        let _ = app.studio(cadence_app::StudioCommand::Quit).unwrap();
        let confirm_frame = app.frame_view(&snap, STATUS);
        let Some(OverlayView::Confirm { buttons, .. }) = &confirm_frame.overlay else {
            panic!("expected dirty Quit confirmation overlay");
        };
        let labels_and_keys: Vec<(&str, &str)> = buttons
            .iter()
            .map(|b| (b.label.as_str(), b.shortcut.as_str()))
            .collect();
        assert_eq!(
            labels_and_keys,
            vec![
                ("Save & Quit", "S"),
                ("Discard & Quit", "Y/Enter"),
                ("Cancel", "Esc"),
            ]
        );
        let dl = build_dl(&confirm_frame);
        assert_eq!(
            dl.hits().hit_test(12.0, 200.0).map(|e| e.target),
            Some(HitTarget::Overlay(OverlayHit::Backdrop))
        );
        assert!(dl
            .hits()
            .find_target(HitTarget::Overlay(OverlayHit::Card))
            .is_some());
        let mut prev_x = f32::NEG_INFINITY;
        for (idx, btn) in buttons.iter().enumerate() {
            let target = HitTarget::Overlay(OverlayHit::ActionButton(idx));
            assert_target_topmost(&dl, target);
            let x = dl.hits().find_target(target).unwrap().bounds.x;
            assert!(
                x > prev_x,
                "Confirm action button {idx} must lay out left-to-right"
            );
            prev_x = x;
            assert!(
                has_text(&dl, &btn.label),
                "Confirm button {idx} label '{}' must render",
                btn.label
            );
            assert!(
                has_text(&dl, &btn.shortcut),
                "Confirm button {idx} shortcut '{}' must render",
                btn.shortcut
            );
        }

        // 7. Sample Browser (absolute entry index)
        let mut browser_frame = app.frame_view(&snap, STATUS);
        browser_frame.overlay = Some(OverlayView::Browser(BrowserView {
            actions: vec![
                cadence_app::BrowserAction::Audition,
                cadence_app::BrowserAction::Load,
            ],
            title: "Sample Browser".into(),
            destination: "Sampler".into(),
            sample_meta_line: None,
            query: String::new(),
            searching: false,
            total: 12,
            filtered: 12,
            first: 4,
            selected: 5,
            scroll_offset: None,
            entries: vec![
                BrowserEntryView {
                    index: 4,
                    label: "kick_04.wav".into(),
                    category: "drums".into(),
                    path: "samples/drums/kick_04.wav".into(),
                    selected: false,
                },
                BrowserEntryView {
                    index: 5,
                    label: "snare_05.wav".into(),
                    category: "drums".into(),
                    path: "samples/drums/snare_05.wav".into(),
                    selected: true,
                },
            ],
            loading: false,
            error: None,
            sample: None,
            status: "12 samples".into(),
            hints: Vec::new(),
        }));
        let dl = build_dl(&browser_frame);
        assert_eq!(
            dl.hits().hit_test(12.0, 200.0).map(|e| e.target),
            Some(HitTarget::Overlay(OverlayHit::Backdrop))
        );
        assert_target_topmost(&dl, HitTarget::Overlay(OverlayHit::Search));
        assert_target_topmost(&dl, HitTarget::Overlay(OverlayHit::Row(4)));
        assert_target_topmost(&dl, HitTarget::Overlay(OverlayHit::Row(5)));
    }
}
