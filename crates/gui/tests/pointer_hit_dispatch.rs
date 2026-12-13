//! End-to-end pointer hit-testing and dispatch integration tests across Chrome, every deck,
//! and modal overlays.
//!
//! Every test renders a real `App` → `FrameView` → `build_display_list` frame, resolves live
//! logical screen coordinates directly from the co-emitted `HitMap` (`dl.hits().find_target`),
//! and drives `PointerController::apply_synthetic_gesture` against that exact hit map.

#[path = "pointer_hit_dispatch/lens_sources.rs"]
mod lens_sources;

#[path = "pointer_hit_dispatch/sample_markers.rs"]
mod sample_markers;

use cadence_app::drafts::SoundChoice;
use cadence_app::layout::DeckKind;
use cadence_app::pointer::{ViewportOp, ViewportTarget};
use cadence_app::view::{
    ArrangeDeckView, DeckView, EffectDeckView, FrameView, MixerDeckView, MixerSlot, OverlayView,
    PatternContentView, PatternDeckView, RackLensVisualView, RackTab, SampleDeckView,
};
use cadence_app::StudioCommand;
use cadence_app::{App, FileDialogKind, FileHubTab, GraphMode};
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::material::{Edit, Node, NodeBody, Project, ValuePoint, ValueUnit};
use cadence_core::mixer::{
    EffectDevice, EffectKind, EffectParam, EqPatch, FilterPatch, OutParam, RackRef, RackRole,
};
use cadence_core::music::NoteEvent;
use cadence_core::params::{ParamRef, ValueMode};
use cadence_core::rack::{
    EnvModule, FilterMode, FilterModule, InPort, LfoModule, ModuleKind, ModuleParam, OutModule,
    PatchCable, RackModule, RackPatch, RackZone, SampleLoopMode, VcoModule, VoiceSettings,
    Waveform,
};
use cadence_core::runtime::AudioSnapshot;
use cadence_core::sampler::{write_wav_with_metadata, SampleLibrary, SampleMetadata, SampleSlice};
use cadence_gui::decks::build_display_list;
use cadence_gui::display::DisplayList;
use cadence_gui::hit::{
    ArrangeHit, BankHit, ChromeHit, DevicesHit, EffectHit, EqBandKind, GraphHit, HitEntry,
    HitTarget, MacroHit, MixerHit, OrbitHit, OverlayHit, PatternHit, RackHit, RadialHit, SampleHit,
    TakeHit,
};
use cadence_gui::pointer::{
    dispatch_pointer_gesture_on_frame, PointerButtonKind, PointerController, PointerEvent,
    PointerMods, PointerResult, RadialRequest, SyntheticPointerGesture, FINE_PRECISION_SCALE,
};
use cadence_gui::theme::Theme;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const VIEWPORT_W: f32 = 1440.0;
const VIEWPORT_H: f32 = 900.0;
const STATUS_LINE: &str = "Ready · 48 kHz";

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "cadence-pointer-{label}-{}-{id}",
            std::process::id()
        ));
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

fn demo_app(name: &str) -> App {
    App::new_in_memory(Project::demo(), PathBuf::from(format!("{name}.json"))).unwrap()
}

fn render_frame(app: &App) -> (FrameView, DisplayList) {
    build_frame(app.frame_view(&AudioSnapshot::default(), STATUS_LINE))
}

fn render_frame_at_scale(app: &App, scale: f32) -> (FrameView, DisplayList) {
    let mut frame = app.frame_view(&AudioSnapshot::default(), STATUS_LINE);
    frame.chrome.ui_scale = scale;
    build_frame(frame)
}

fn build_frame(frame: FrameView) -> (FrameView, DisplayList) {
    let theme = Theme::from_id(frame.chrome.theme);
    let dl = build_display_list(&frame, VIEWPORT_W, VIEWPORT_H, 1.0, &theme);
    (frame, dl)
}

/// Find a logical point where `target` is the topmost hit in `dl.hits()`, checking its
/// analytical anchor first and falling back to an exposed interior scan inside `bounds ∩ clip`.
fn visible_hit_point(dl: &DisplayList, target: HitTarget) -> [f32; 2] {
    let entry = dl
        .hits()
        .find_target(target)
        .unwrap_or_else(|| panic!("expected hit target {target:?} to be emitted in HitMap"));
    let anchor = entry.shape.anchor_point();
    if dl.hits().hit_test(anchor[0], anchor[1]).map(|e| e.target) == Some(target) {
        return anchor;
    }
    let min_x = entry.bounds.x.max(entry.clip.x);
    let max_x = entry.bounds.right().min(entry.clip.right());
    let min_y = entry.bounds.y.max(entry.clip.y);
    let max_y = entry.bounds.bottom().min(entry.clip.bottom());
    let w = (max_x - min_x).max(0.0);
    let h = (max_y - min_y).max(0.0);
    for &fy in &[0.06_f32, 0.15, 0.5, 0.25, 0.75, 0.9, 0.02, 0.98] {
        for &fx in &[0.06_f32, 0.2, 0.5, 0.8, 0.12, 0.35, 0.65, 0.94, 0.02] {
            let x = min_x + w * fx;
            let y = min_y + h * fy;
            if dl.hits().hit_test(x, y).map(|e| e.target) == Some(target) {
                return [x, y];
            }
        }
    }
    panic!(
        "target {target:?} (bounds {:?}, clip {:?}) had no unoccluded hit point",
        entry.bounds, entry.clip
    );
}

fn find_first_entry(dl: &DisplayList, pred: impl Fn(&HitEntry) -> bool) -> HitEntry {
    *dl.hits()
        .entries()
        .iter()
        .find(|e| pred(e))
        .expect("matching hit entry in DisplayList")
}

fn click_target(
    ctrl: &mut PointerController,
    app: &mut App,
    frame: &FrameView,
    dl: &DisplayList,
    target: HitTarget,
) -> PointerResult {
    let [x, y] = visible_hit_point(dl, target);
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x,
            y,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        app,
        &cadence_core::runtime::AudioSnapshot::default(),
        frame,
        dl.hits(),
    )
}

fn double_click_target(
    ctrl: &mut PointerController,
    app: &mut App,
    frame: &FrameView,
    dl: &DisplayList,
    target: HitTarget,
) -> PointerResult {
    let [x, y] = visible_hit_point(dl, target);
    dispatch_pointer_gesture_on_frame(
        ctrl,
        SyntheticPointerGesture::DoubleClick {
            x,
            y,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        app,
        &cadence_core::runtime::AudioSnapshot::default(),
        frame,
        VIEWPORT_W,
        VIEWPORT_H,
        1.0,
    )
}

fn drag_target(
    ctrl: &mut PointerController,
    app: &mut App,
    (frame, dl): (&FrameView, &DisplayList),
    target: HitTarget,
    delta: [f32; 2],
    mods: PointerMods,
    steps: usize,
) -> PointerResult {
    let [x, y] = visible_hit_point(dl, target);
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: x,
            from_y: y,
            to_x: x + delta[0],
            to_y: y + delta[1],
            button: PointerButtonKind::Left,
            mods,
            steps,
        },
        app,
        &cadence_core::runtime::AudioSnapshot::default(),
        frame,
        dl.hits(),
    )
}

fn find_arrange_view(frame: &FrameView) -> &ArrangeDeckView {
    frame
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(v) => Some(v),
            _ => None,
        })
        .expect("ArrangeDeckView")
}

fn find_pattern_view(frame: &FrameView) -> &PatternDeckView {
    frame
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Pattern(v) => Some(v),
            _ => None,
        })
        .expect("PatternDeckView")
}

fn find_effect_view(frame: &FrameView) -> &EffectDeckView {
    frame
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Effect(v) => Some(v),
            _ => None,
        })
        .expect("EffectDeckView")
}

fn find_mixer_view(frame: &FrameView) -> &MixerDeckView {
    frame
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Mixer(v) => Some(v),
            _ => None,
        })
        .expect("MixerDeckView")
}

fn find_sample_view(frame: &FrameView) -> &SampleDeckView {
    frame
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Sample(v) => Some(v),
            _ => None,
        })
        .expect("SampleDeckView")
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
    write_wav_with_metadata(path, &left, Some(&right), sr, &meta).expect("write synthetic wav");
}

#[test]
fn chrome_play_follow_breadcrumb_and_deck_focus_dispatch() {
    let mut app = demo_app("chrome_dispatch");
    let mut ctrl = PointerController::new();

    // Play toggle via rendered Chrome PlayToggle hit target.
    assert!(!app.playback().playing());
    let (frame, dl) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Chrome(ChromeHit::PlayToggle),
    );
    assert!(app.playback().playing());
    let (frame, dl) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Chrome(ChromeHit::PlayToggle),
    );
    assert!(!app.playback().playing());

    // Follow toggle cycles FollowMode.
    let follow_before = app.playback().follow_mode();
    let (frame, dl) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Chrome(ChromeHit::FollowToggle),
    );
    assert_ne!(app.playback().follow_mode(), follow_before);

    // Deck focus switch between visible tiled decks (Arrange -> Pattern -> Arrange).
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Arrange)
    );
    let (frame, dl) = render_frame(&app);
    let pattern_tile = frame
        .decks
        .iter()
        .find(|d| d.kind == DeckKind::Pattern)
        .expect("Pattern tile")
        .id;
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Chrome(ChromeHit::TileHeader(pattern_tile)),
    );
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Pattern)
    );

    let arrange_tile = frame
        .decks
        .iter()
        .find(|d| d.kind == DeckKind::Arrange)
        .expect("Arrange tile")
        .id;
    let (frame, dl) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Chrome(ChromeHit::TileHeader(arrange_tile)),
    );
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Arrange)
    );

    // Breadcrumb trail navigation: Arrange -> Pattern -> Mixer -> Macros, then click TrailCrumb(2) -> Mixer & TrailCrumb(0) -> Arrange.
    let first_node = app.document().project().nodes[0].id;
    app.view(cadence_app::ViewOp::SelectNode { node: first_node })
        .unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Macros)).unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Macros)
    );
    let (frame, dl) = render_frame(&app);
    assert_eq!(frame.chrome.trail.len(), 4);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Chrome(ChromeHit::TrailCrumb(2)),
    );
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Mixer)
    );
    let (frame, dl) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Chrome(ChromeHit::TrailCrumb(0)),
    );
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Arrange)
    );
}

#[test]
fn output_body_focus_header_zoom_restore_and_dock() {
    let mut app = demo_app("output-focus");
    let mut ctrl = PointerController::new();
    app.view(cadence_app::ViewOp::set_monitor(true)).unwrap();
    let output = app.layout().find_kind(DeckKind::Output).unwrap();
    let score = app.layout().find_kind(DeckKind::Arrange).unwrap();
    let body = HitTarget::Chrome(ChromeHit::DeckBody {
        tile: output,
        kind: DeckKind::Output,
    });
    let score_body = HitTarget::Chrome(ChromeHit::DeckBody {
        tile: score,
        kind: DeckKind::Arrange,
    });
    let header = HitTarget::Chrome(ChromeHit::TileHeader(output));
    let (frame, dl) = render_frame(&app);
    let original = dl.hits().find_target(body).unwrap().bounds;
    assert_ne!(frame.focused, output);
    click_target(&mut ctrl, &mut app, &frame, &dl, body);

    let (frame, dl) = render_frame(&app);
    assert_eq!(frame.focused, output);
    let title = frame
        .decks
        .iter()
        .find_map(|slot| match &slot.view {
            DeckView::Output(view) if slot.focused => Some(view.title),
            _ => None,
        })
        .expect("focused Output slot");
    let ink = dl.text_runs().find(|run| run.text == title).unwrap().color;
    assert_eq!(ink, Theme::from_id(frame.chrome.theme).accent.routing);
    double_click_target(&mut ctrl, &mut app, &frame, &dl, header);

    let (frame, dl) = render_frame(&app);
    assert!(frame.zoomed);
    assert_eq!(frame.focused, output);
    assert!(dl.hits().find_target(body).unwrap().bounds.h > original.h);
    assert!(dl.hits().find_target(score_body).is_none());
    assert!(!frame.chrome.show_compact_meter);
    double_click_target(&mut ctrl, &mut app, &frame, &dl, header);

    let (frame, dl) = render_frame(&app);
    assert!(!frame.zoomed);
    assert_eq!(dl.hits().find_target(body).unwrap().bounds, original);
    let destination = dl.hits().find_target(score_body).unwrap().bounds;
    let [x, y] = visible_hit_point(&dl, header);
    let delta = [
        destination.x + destination.w * 0.10 - x,
        destination.center()[1] - y,
    ];
    drag_target(
        &mut ctrl,
        &mut app,
        (&frame, &dl),
        header,
        delta,
        PointerMods::default(),
        8,
    );

    let (frame, dl) = render_frame(&app);
    let docked = dl.hits().find_target(body).unwrap().bounds;
    let beside = dl.hits().find_target(score_body).unwrap().bounds;
    assert_eq!(frame.focused, output);
    assert!(docked.right() <= beside.x);
    assert_eq!(docked.y, beside.y);
    assert_eq!(docked.h, beside.h);
    assert_eq!(
        frame
            .decks
            .iter()
            .filter(|slot| slot.kind == DeckKind::Output)
            .count(),
        1
    );
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Chrome(ChromeHit::TileCloseButton(output)),
    );
    assert!(!app.editor().workspace().monitor_visible());
    assert_ne!(app.layout().focus(), output);
}

#[test]
fn output_auto_meter_tracks_the_visible_tiles_when_score_is_maximized() {
    fn assert_master_bars(frame: &FrameView, dl: &DisplayList, expected: bool) {
        assert_eq!(frame.chrome.show_compact_meter, expected);
        let master = dl
            .hits()
            .find_target(HitTarget::Chrome(ChromeHit::ClipClear))
            .unwrap()
            .bounds;
        let track = Theme::from_id(frame.chrome.theme)
            .meter
            .track_bg
            .to_linear();
        let bars = dl
            .base
            .quads
            .iter()
            .filter(|quad| {
                let [x, y, w, h] = quad.rect;
                quad.color_top == track
                    && x >= master.x
                    && y >= master.y
                    && x + w <= master.right()
                    && y + h <= master.bottom()
            })
            .count();
        assert_eq!(bars, if expected { 2 } else { 0 });
    }

    let mut app = demo_app("output-auto-meter");
    assert_eq!(
        app.config().top_bar_meter,
        cadence_core::config::TopBarMeterMode::Auto
    );
    app.view(cadence_app::ViewOp::set_monitor(true)).unwrap();
    let score = app.layout().find_kind(DeckKind::Arrange).unwrap();
    let header = HitTarget::Chrome(ChromeHit::TileHeader(score));
    let mut ctrl = PointerController::new();
    let (frame, dl) = render_frame(&app);
    assert_master_bars(&frame, &dl, false);
    double_click_target(&mut ctrl, &mut app, &frame, &dl, header);

    let (frame, dl) = render_frame(&app);
    assert!(frame.zoomed && frame.focused == score);
    assert!(
        app.editor().workspace().monitor_visible(),
        "Output remains in the workspace"
    );
    assert_master_bars(&frame, &dl, true);
    double_click_target(&mut ctrl, &mut app, &frame, &dl, header);

    let (frame, dl) = render_frame(&app);
    assert!(!frame.zoomed);
    assert_master_bars(&frame, &dl, false);
}

#[test]
fn arrange_ruler_mute_solo_placement_move_resize_open_and_zoom_dispatch() {
    let mut app = demo_app("arrange_dispatch");
    if !app.layout().zoomed() {
        app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
    }
    let mut ctrl = PointerController::new();

    // 1. Ruler seek to right half of rendered ruler.
    let (frame, dl) = render_frame(&app);
    let ruler = dl
        .hits()
        .find_target(HitTarget::Arrange(ArrangeHit::Ruler))
        .expect("Arrange Ruler hit");
    let seek_x = ruler.bounds.x + ruler.bounds.w * 0.6;
    let seek_y = ruler.bounds.center()[1];
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: seek_x,
            y: seek_y,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &frame,
        dl.hits(),
    );
    let (after_seek, _) = render_frame(&app);
    assert!(find_arrange_view(&after_seek).cursor_step > 0);

    // 2. Lane mute & solo clicks.
    let (frame, dl) = render_frame(&app);
    let lane_id = app.document().project().lanes[0].id;
    assert!(!app.document().flags().lane_muted(lane_id));
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Arrange(ArrangeHit::LaneMute { lane_id }),
    );
    assert!(app.document().flags().lane_muted(lane_id));
    let (frame, dl) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Arrange(ArrangeHit::LaneSolo { lane_id }),
    );
    assert!(app.document().flags().lane_solo(lane_id));

    // 3. Find a placement with trailing room so move & right-edge resize succeed cleanly.
    let (frame, dl) = render_frame(&app);
    let placement_entry = dl
        .hits()
        .entries()
        .iter()
        .filter(|e| matches!(e.target, HitTarget::Arrange(ArrangeHit::Placement { .. })))
        .max_by_key(|e| match e.target {
            HitTarget::Arrange(ArrangeHit::Placement {
                start_step,
                length_steps,
                ..
            }) => start_step + length_steps,
            _ => 0,
        })
        .copied()
        .expect("Arrange placement hit");
    let HitTarget::Arrange(ArrangeHit::Placement {
        lane_id: pl_lane,
        placement_id: pl_id,
        start_step: pl_start,
        length_steps: pl_len,
    }) = placement_entry.target
    else {
        unreachable!();
    };
    let find_pl = |a: &App| -> (i32, u32) {
        a.document()
            .project()
            .lanes
            .iter()
            .find_map(|l| {
                l.placements
                    .iter()
                    .find(|p| p.id == pl_id)
                    .map(|p| (p.start_step, p.length_steps))
            })
            .expect("placement exists")
    };

    // Single-click selects placement without leaving Arrange.
    click_target(&mut ctrl, &mut app, &frame, &dl, placement_entry.target);
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Arrange)
    );

    // Move placement right across 8 drag steps -> single Undo restores exact start.
    let (frame, dl) = render_frame(&app);
    let move_res = drag_target(
        &mut ctrl,
        &mut app,
        (&frame, &dl),
        placement_entry.target,
        [64.0, 0.0],
        PointerMods::default(),
        8,
    );
    assert!(move_res.outcome.changed);
    assert!(find_pl(&app).0 > pl_start as i32);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(find_pl(&app).0, pl_start as i32);

    // Resize right edge across 6 drag steps -> single Undo restores exact length.
    let (frame, dl) = render_frame(&app);
    let resize_target = HitTarget::Arrange(ArrangeHit::PlacementResizeRight {
        lane_id: pl_lane,
        placement_id: pl_id,
        start_step: pl_start,
        length_steps: pl_len,
    });
    let resize_res = drag_target(
        &mut ctrl,
        &mut app,
        (&frame, &dl),
        resize_target,
        [64.0, 0.0],
        PointerMods::default(),
        6,
    );
    assert!(resize_res.outcome.changed);
    assert!(find_pl(&app).1 > pl_len);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(find_pl(&app).1, pl_len);

    // 4. Cmd/Ctrl+Wheel horizontal zoom, Alt/Option+Wheel vertical zoom, and reset.
    let (frame, dl) = render_frame(&app);
    let body_pt = visible_hit_point(&dl, HitTarget::Arrange(ArrangeHit::TimelineBody));
    let h_before = find_arrange_view(&frame).zoom;
    let v_before = find_arrange_view(&frame).vertical_zoom;
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Wheel {
            x: body_pt[0],
            y: body_pt[1],
            delta_x: 0.0,
            delta_y: 3.0,
            mods: PointerMods {
                ctrl: true,
                ..PointerMods::default()
            },
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &frame,
        dl.hits(),
    );
    let (after_h, dl_h) = render_frame(&app);
    assert!(find_arrange_view(&after_h).zoom > h_before);

    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Wheel {
            x: body_pt[0],
            y: body_pt[1],
            delta_x: 0.0,
            delta_y: 3.0,
            mods: PointerMods {
                alt: true,
                ..PointerMods::default()
            },
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &after_h,
        dl_h.hits(),
    );
    let (after_v, _) = render_frame(&app);
    assert!(find_arrange_view(&after_v).vertical_zoom > v_before);

    app.view(ViewportOp::ResetDeckZoom {
        target: ViewportTarget::active(DeckKind::Arrange),
    })
    .unwrap();
    let (after_reset, dl_reset) = render_frame(&app);
    assert!((find_arrange_view(&after_reset).zoom - 1.0).abs() < 1e-4);
    assert!((find_arrange_view(&after_reset).vertical_zoom - 1.0).abs() < 1e-4);

    // 5. Double-click placement opens Pattern deck.
    double_click_target(
        &mut ctrl,
        &mut app,
        &after_reset,
        &dl_reset,
        placement_entry.target,
    );
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Pattern)
    );
}

#[test]
fn full_length_value_curve_keeps_short_pulses_and_pinch_position() {
    let mut app = demo_app("automation");
    let period = 1024;
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Filter envelope".into()),
        body: NodeBody::Values {
            unit: ValueUnit::Normalized,
            mode: ValueMode::Hold,
            period,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.15,
                },
                ValuePoint {
                    step: 769,
                    value: 0.9,
                },
                ValuePoint {
                    step: 770,
                    value: 0.15,
                },
                ValuePoint {
                    step: 1023,
                    value: 0.35,
                },
            ],
        },
    })
    .unwrap();
    let revision = app.document().revision();
    app.press_keys(["Ctrl+-", "f"]).unwrap();
    let (frame, dl) = render_frame(&app);
    let view = find_pattern_view(&frame);
    assert_eq!((view.page_start, view.page_steps), (0, 1024));
    assert_eq!(view.zoom_label(), "1.56%");
    let PatternContentView::Values { curve, points, .. } = &view.content else {
        panic!("expected Values")
    };
    assert_eq!(points.len(), 4);
    assert!(curve
        .windows(4)
        .any(|w| w == [(769., 0.15), (769., 0.9), (770., 0.9), (770., 0.15)]));
    let axis = dl
        .hits()
        .find_target(HitTarget::Pattern(PatternHit::ValueCanvas))
        .unwrap()
        .bounds;
    let mut ctrl = PointerController::new();
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Pinch {
            x: axis.x + axis.w * 0.75,
            y: axis.center()[1],
            delta: 1.0,
            mods: PointerMods::default(),
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &frame,
        dl.hits(),
    );
    let (zoomed, _) = render_frame(&app);
    let view = find_pattern_view(&zoomed);
    assert_eq!(view.page_start + view.page_steps * 3 / 4, 768);
    assert!(view.page_steps < 1024);
    app.press_keys(["f"]).unwrap();
    assert_eq!(find_pattern_view(&render_frame(&app).0).page_steps, 1024);
    app.press_keys(["f"]).unwrap();
    assert_eq!(find_pattern_view(&render_frame(&app).0).page_steps, 16);
    assert_eq!(app.document().revision(), revision);
}

#[test]
fn pattern_rhythm_pad_velocity_gate_coalesced_drags_and_zoom_dispatch() {
    let mut app = demo_app("pattern_dispatch");
    if !app.layout().zoomed() {
        app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
    }
    let mut ctrl = PointerController::new();

    // 1. Rhythm pad toggle via rendered RhythmPad hit target.
    let rhythm_id = app.document().project().max_id() + 1;
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::PutNode {
            node: Node::named(
                rhythm_id,
                "PulseRhythm",
                NodeBody::Rhythm {
                    steps: vec![false; 16],
                },
            ),
        },
    })
    .unwrap();
    app.view(cadence_app::ViewOp::SelectNode { node: rhythm_id })
        .unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
        .unwrap();

    let (frame, dl) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Pattern(PatternHit::RhythmPad { step: 5 }),
    );
    let NodeBody::Rhythm { steps } = &app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.id == rhythm_id)
        .unwrap()
        .body
    else {
        panic!("expected rhythm node");
    };
    assert!(steps[5]);

    // 2. Notes piano-roll velocity stem drag & gate resize with single-Undo coalescing + H/V zoom.
    let notes_id = app.document().project().max_id() + 1;
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::PutNode {
            node: Node::named(
                notes_id,
                "EditableNotes",
                NodeBody::Notes {
                    length_steps: 16,
                    events: vec![
                        NoteEvent::midi(2, 60)
                            .with_velocity(Velocity::new(0.60).unwrap())
                            .with_gate(NoteGate::new(2.0).unwrap()),
                        NoteEvent::midi(8, 67)
                            .with_velocity(Velocity::new(0.75).unwrap())
                            .with_gate(NoteGate::new(1.5).unwrap()),
                    ],
                },
            ),
        },
    })
    .unwrap();
    app.view(cadence_app::ViewOp::SelectNode { node: notes_id })
        .unwrap();

    let read_note0 = |a: &App| -> (f32, f32) {
        let NodeBody::Notes { events, .. } = &a
            .document()
            .project()
            .nodes
            .iter()
            .find(|n| n.id == notes_id)
            .unwrap()
            .body
        else {
            panic!("expected notes node");
        };
        (events[0].velocity.as_f32(), events[0].gate.as_f32())
    };
    let (vel_before, gate_before) = read_note0(&app);

    // Drag velocity stem upward across 6 steps -> coalesced single Undo.
    let (frame, dl) = render_frame(&app);
    let vel_target = HitTarget::Pattern(PatternHit::VelocityStem { step: 2, voice: 0 });
    let vel_res = drag_target(
        &mut ctrl,
        &mut app,
        (&frame, &dl),
        vel_target,
        [0.0, -48.0],
        PointerMods::default(),
        6,
    );
    assert!(vel_res.outcome.changed);
    assert!(read_note0(&app).0 > vel_before + 0.10);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!((read_note0(&app).0 - vel_before).abs() < 1e-4);

    // Drag note right-edge gate resize right across 6 steps -> coalesced single Undo.
    let (frame, dl) = render_frame(&app);
    let gate_target = HitTarget::Pattern(PatternHit::NoteResizeRight {
        step: 2,
        voice: 0,
        midi: 60,
    });
    let gate_res = drag_target(
        &mut ctrl,
        &mut app,
        (&frame, &dl),
        gate_target,
        [72.0, 0.0],
        PointerMods::default(),
        6,
    );
    assert!(gate_res.outcome.changed);
    assert!(read_note0(&app).1 > gate_before + 0.25);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!((read_note0(&app).1 - gate_before).abs() < 1e-4);

    // H & V wheel zoom on Pattern piano roll.
    let (frame, dl) = render_frame(&app);
    let roll_pt = visible_hit_point(&dl, HitTarget::Pattern(PatternHit::PianoRollBody));
    let h_before = find_pattern_view(&frame).zoom;
    let v_before = frame.deck_zoom.pattern_v;
    assert!(matches!(
        find_pattern_view(&frame).content,
        PatternContentView::Notes { .. }
    ));

    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Wheel {
            x: roll_pt[0],
            y: roll_pt[1],
            delta_x: 0.0,
            delta_y: 3.0,
            mods: PointerMods {
                ctrl: true,
                ..PointerMods::default()
            },
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &frame,
        dl.hits(),
    );
    let (after_h, dl_h) = render_frame(&app);
    assert!(find_pattern_view(&after_h).zoom > h_before);

    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Wheel {
            x: roll_pt[0],
            y: roll_pt[1],
            delta_x: 0.0,
            delta_y: 3.0,
            mods: PointerMods {
                alt: true,
                ..PointerMods::default()
            },
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &after_h,
        dl_h.hits(),
    );
    let (after_v, _) = render_frame(&app);
    assert!(after_v.deck_zoom.pattern_v > v_before);
}

#[test]
fn material_patchbay_gestures_preserve_pinned_siblings_and_the_panel() {
    use cadence_app::layout::{
        GraphViewport, MaterialEditScope, MaterialRackTab, SplitAxis, TileId,
    };
    use cadence_app::pointer::{MaterialOp, WorkspaceOp};
    use cadence_core::material::{Section, TransformOp};

    fn pattern(frame: &FrameView, tile: TileId) -> &PatternDeckView {
        frame
            .decks
            .iter()
            .find_map(|slot| match &slot.view {
                DeckView::Pattern(p) if slot.id == tile => Some(p),
                _ => None,
            })
            .unwrap()
    }
    fn graph(frame: &FrameView, tile: TileId) -> &cadence_app::view::MaterialPatchbayView {
        pattern(frame, tile)
            .material_rack
            .as_ref()
            .unwrap()
            .patchbay
            .as_ref()
            .unwrap()
    }
    let mut project = Project::empty();
    for id in 1..=16 {
        project.nodes.push(Node::named(
            id,
            format!("Gate {id}"),
            NodeBody::Rhythm {
                steps: vec![true; 32],
            },
        ));
    }
    project.nodes.push(Node::named(
        17,
        "All gates",
        NodeBody::Apply {
            op: TransformOp::Stack,
            main: 1,
            side: (2..=16).collect(),
            bypassed: false,
        },
    ));
    for id in 18..=24 {
        project.nodes.push(Node::named(
            id,
            format!("Delay {id}"),
            NodeBody::Apply {
                op: TransformOp::Shift { steps: 1 },
                main: id - 1,
                side: vec![],
                bypassed: false,
            },
        ));
    }
    project.nodes.push(Node::named(
        25,
        "Alternate",
        NodeBody::Rhythm {
            steps: vec![false; 32],
        },
    ));
    let mut section = Section::new(26, "Chorus", 16);
    section.node_overrides.push((16, 25));
    project.sections.push(section);
    let mut app = App::new_in_memory(project, "material-twins.json".into()).unwrap();
    let first = app.layout().find_kind(DeckKind::Pattern).unwrap();
    let open = |app: &mut App, tile| {
        app.pointer_material(MaterialOp::SelectMaterialStage {
            tile,
            node_id: 24,
            step: Some(4),
        })
        .unwrap();
        app.pointer_material(MaterialOp::SetMaterialRackTab {
            tile,
            tab: MaterialRackTab::Patchbay,
        })
        .unwrap();
        app.view(WorkspaceOp::ToggleTilePin(tile)).unwrap();
    };
    open(&mut app, first);
    app.view(WorkspaceOp::SplitTile {
        tile: first,
        axis: SplitAxis::Horizontal,
        kind: Some(DeckKind::Pattern),
    })
    .unwrap();
    let second = app.layout().focus();
    open(&mut app, second);
    let (_, dl) = render_frame(&app);
    let split = dl
        .hits()
        .entries()
        .iter()
        .find_map(|e| match e.target {
            HitTarget::Chrome(ChromeHit::SplitGutter {
                split_id,
                axis: SplitAxis::Horizontal,
            }) => Some(split_id),
            _ => None,
        })
        .unwrap();
    app.view(WorkspaceOp::ResizeSplit { split, ratio: 0.27 })
        .unwrap();
    let mut ctrl = PointerController::new();
    let revision = app.document().revision();
    let (before, dl) = render_frame(&app);
    let [x, y] = dl
        .hits()
        .find_target(HitTarget::Chrome(ChromeHit::DeckBody {
            tile: first,
            kind: DeckKind::Pattern,
        }))
        .unwrap()
        .bounds
        .center();
    let panel = |frame: &FrameView| {
        let p = pattern(frame, first);
        (p.page_start, p.page_steps, p.cursor, p.zoom)
    };
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Pinch {
            x,
            y,
            delta: 0.1,
            mods: PointerMods::default(),
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &before,
        dl.hits(),
    );
    let (pinched, _) = render_frame(&app);
    assert!(graph(&pinched, first).viewport.horizontal > 1.0);
    assert_eq!(graph(&pinched, second).viewport, GraphViewport::default());
    for (delta, mods) in [
        (
            [0.0, 3.0],
            PointerMods {
                ctrl: true,
                ..Default::default()
            },
        ),
        (
            [0.0, 3.0],
            PointerMods {
                alt: true,
                ..Default::default()
            },
        ),
        ([4.0, 0.0], PointerMods::default()),
        ([4.0, 0.0], PointerMods::default()),
        ([0.0, -4.0], PointerMods::default()),
    ] {
        let (frame, dl) = render_frame(&app);
        ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::Wheel {
                x,
                y,
                delta_x: delta[0],
                delta_y: delta[1],
                mods,
            },
            &mut app,
            &cadence_core::runtime::AudioSnapshot::default(),
            &frame,
            dl.hits(),
        );
    }
    let (moved, dl) = render_frame(&app);
    let viewport = graph(&moved, first).viewport;
    assert_eq!(moved.focused, second);
    assert_eq!(graph(&moved, second).viewport, GraphViewport::default());
    assert!(viewport.horizontal > 1.0 && viewport.vertical > 1.0);
    assert_eq!(viewport.column, Some(0));
    assert_eq!(viewport.row, Some(4));
    assert_eq!(panel(&moved), panel(&before));
    let hit = |id| {
        HitTarget::Pattern(PatternHit::PatchbayNode {
            tile: first,
            node_id: id,
        })
    };
    assert!(dl.hits().find_target(hit(5)).is_some());
    let mut scroll = |dx, dy| {
        let (frame, dl) = render_frame(&app);
        ctrl.apply_synthetic_gesture(
            SyntheticPointerGesture::Wheel {
                x,
                y,
                delta_x: dx,
                delta_y: dy,
                mods: PointerMods::default(),
            },
            &mut app,
            &cadence_core::runtime::AudioSnapshot::default(),
            &frame,
            dl.hits(),
        );
        let (_, after) = render_frame(&app);
        (1..=24)
            .filter_map(|id| {
                let entry = after.hits().find_target(hit(id))?;
                let [x, y] = entry.bounds.center();
                entry
                    .contains(x, y)
                    .then_some((id, x.to_bits(), y.to_bits()))
            })
            .collect::<Vec<_>>()
    };
    // Repeated motion at either edge cannot accumulate invisible steps.
    for _ in 0..4 {
        scroll(0., -6.);
    }
    let bottom = scroll(0., -6.);
    assert!(bottom.iter().any(|&(id, _, _)| id == 16));
    assert_ne!(
        bottom,
        scroll(0., 1.),
        "the first reverse wheel tick must expose the preceding row"
    );
    for _ in 0..4 {
        scroll(-6., 0.);
    }
    let right = scroll(-6., 0.);
    assert!(right.iter().any(|&(id, _, _)| id == 24));
    assert_ne!(
        right,
        scroll(1., 0.),
        "the first reverse wheel tick must move the final column"
    );
    for _ in 0..4 {
        scroll(6., 0.);
    }
    let left = scroll(6., 0.);
    assert_ne!(
        left,
        scroll(-1., 0.),
        "the first reverse wheel tick must move the first column"
    );
    app.pointer_material(MaterialOp::SelectMaterialStage {
        tile: first,
        node_id: 16,
        step: None,
    })
    .unwrap();
    let (selected, dl) = render_frame(&app);
    assert!(dl.hits().find_target(hit(16)).is_some());
    let centered = graph(&selected, first).viewport;
    assert_eq!((centered.column, centered.row), (None, None));
    assert_eq!(centered.horizontal, viewport.horizontal);
    app.view(ViewportOp::ScrollDeck {
        target: ViewportTarget::tile(first, DeckKind::Pattern),
        delta_x: 1.0,
        delta_y: -4.0,
    })
    .unwrap();
    app.pointer_material(MaterialOp::SetMaterialEditScope {
        tile: first,
        scope: MaterialEditScope::SharedSection(26),
    })
    .unwrap();
    let (scoped, dl) = render_frame(&app);
    assert_eq!(graph(&scoped, first).viewport, centered);
    assert!(dl.hits().find_target(hit(25)).is_some());
    assert!(!graph(&scoped, second)
        .nodes
        .iter()
        .any(|node| node.id == 25));
    app.studio(cadence_app::StudioCommand::ZoomViewReset)
        .unwrap();
    let (reset, _) = render_frame(&app);
    assert_eq!(graph(&reset, first).viewport, GraphViewport::default());
    assert_eq!(app.document().revision(), revision);
}

#[test]
fn wheel_and_zoom_use_the_hovered_sound_rack_twin_without_changing_focus() {
    use cadence_app::layout::{SplitAxis, TileId};
    use cadence_app::pointer::WorkspaceOp;
    use cadence_app::view::DeckSlot;

    fn slot(frame: &FrameView, tile: TileId) -> &DeckSlot {
        frame.decks.iter().find(|slot| slot.id == tile).unwrap()
    }

    fn voice(frame: &FrameView, tile: TileId) -> &cadence_app::view::VoiceRackView {
        let DeckView::Rack(rack) = &slot(frame, tile).view else {
            panic!("expected Sound Rack")
        };
        let RackLensVisualView::Voice(voice) = &rack.visual else {
            panic!("expected Voice Rack")
        };
        voice
    }

    fn labels(frame: &FrameView, tile: TileId) -> Vec<String> {
        let DeckView::Rack(rack) = &slot(frame, tile).view else {
            panic!("expected a Sound Rack")
        };
        rack.controls
            .iter()
            .map(|control| control.label.clone())
            .collect()
    }

    for tab in [RackTab::Panel, RackTab::Patchbay, RackTab::Zones] {
        let mut app = demo_app("rack-wheel");
        let id = app.document().project().voice_racks().next().unwrap().id;
        app.author(cadence_app::MaterialEdit::Edit {
            edit: Edit::UpdateRackVoice {
                id,
                voice: RackPatch::default_synth_kit(),
            },
        })
        .unwrap();
        app.studio(StudioCommand::OpenRack(RackRef::Rack(id)))
            .unwrap();
        let first = app.layout().focus();
        app.view(WorkspaceOp::ToggleTilePin(first)).unwrap();
        app.studio(StudioCommand::SetRackTab(tab)).unwrap();
        if tab == RackTab::Panel {
            app.view(cadence_app::Cursor::Panel(1)).unwrap();
        }
        let original = labels(&render_frame(&app).0, first);
        app.view(WorkspaceOp::SplitTile {
            tile: first,
            axis: SplitAxis::Horizontal,
            kind: Some(DeckKind::Rack),
        })
        .unwrap();
        let second = app.layout().focus();
        assert_ne!(first, second);
        app.studio(StudioCommand::SetRackTab(if tab == RackTab::Panel {
            RackTab::Patchbay
        } else {
            RackTab::Panel
        }))
        .unwrap();
        let mut ctrl = PointerController::new();
        let mut wheel = |app: &mut App, dx, dy, mods| {
            let (frame, dl) = render_frame(app);
            let [x, y] = dl
                .hits()
                .find_target(HitTarget::Chrome(ChromeHit::DeckBody {
                    tile: first,
                    kind: DeckKind::Rack,
                }))
                .unwrap()
                .bounds
                .center();
            ctrl.apply_synthetic_gesture(
                SyntheticPointerGesture::Wheel {
                    x,
                    y,
                    delta_x: dx,
                    delta_y: dy,
                    mods,
                },
                app,
                &cadence_core::runtime::AudioSnapshot::default(),
                &frame,
                dl.hits(),
            );
        };
        wheel(&mut app, -1., 0., PointerMods::default());
        wheel(
            &mut app,
            0.,
            3.,
            PointerMods {
                ctrl: true,
                ..PointerMods::default()
            },
        );
        wheel(
            &mut app,
            0.,
            3.,
            PointerMods {
                alt: true,
                ..PointerMods::default()
            },
        );

        let frame = render_frame(&app).0;
        assert_eq!(frame.focused, second);
        let hovered = slot(&frame, first);
        assert!(hovered.pinned && !hovered.focused);
        assert_eq!(
            labels(&frame, first),
            original,
            "{tab:?} must keep its own projected controls"
        );
        let active = voice(&frame, second);
        let hovered = voice(&frame, first);
        assert_eq!(active.strip_scroll, 0);
        assert_eq!(active.patchbay.viewport, Default::default());
        if tab == RackTab::Patchbay {
            assert_eq!(hovered.patchbay.viewport.column, Some(1));
            assert!(
                hovered.patchbay.viewport.horizontal > 1.
                    && hovered.patchbay.viewport.vertical > 1.
            );
        } else {
            assert_eq!(hovered.strip_scroll, 1, "{tab:?}");
            assert_eq!(hovered.patchbay.viewport, Default::default());
        }
        app.view(WorkspaceOp::FocusTile(first)).unwrap();
        let focused = render_frame(&app).0;
        assert_eq!(voice(&focused, first).strip_scroll, hovered.strip_scroll);
        assert_eq!(
            voice(&focused, first).patchbay.viewport,
            hovered.patchbay.viewport
        );
    }
}

#[test]
fn rack_tabs_module_pills_patchbay_double_click_magnetic_cable_and_filter_drag() {
    let mut project = Project::demo();
    let rack_id = project.voice_racks().next().unwrap().id;
    *project
        .rack_mut(rack_id)
        .unwrap()
        .voice_patch_mut()
        .unwrap() = RackPatch {
        zones: vec![RackZone {
            id: 1,
            name: "Main".into(),
            low_midi: 0,
            high_midi: 127,
            root_midi: 60,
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
                        resonance: 0.35,
                        ..FilterModule::default()
                    }),
                ),
                RackModule::new(3, "Env", ModuleKind::Env(EnvModule::default())),
                RackModule::new(4, "LFO", ModuleKind::Lfo(LfoModule::default())),
                RackModule::new(5, "Out", ModuleKind::Out(OutModule::default())),
            ],
            cables: vec![
                PatchCable::new(1, 1, 2, InPort::In, 1.0),
                PatchCable::new(2, 2, 5, InPort::In, 1.0),
            ],
        }],
        kit_name: String::new(),
        gain_db: 0.0,
        pan: 0.0,
        tune_semitones: 0.0,
        cutoff_hz: 18_500.0,
        resonance: 0.0,
        panel_pins: Vec::new(),
    };
    let mut app = App::new_in_memory(project, PathBuf::from("rack_dispatch.json")).unwrap();
    if !app.layout().zoomed() {
        app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
    }
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    let mut ctrl = PointerController::new();

    let active_rack = |frame: &FrameView| -> (RackTab, Option<u16>) {
        let inst = frame
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Rack(v) => Some(v),
                _ => None,
            })
            .expect("RackLensView");
        let RackLensVisualView::Voice(rack) = &inst.visual else {
            panic!("expected Voice Rack visual");
        };
        let active_mod = rack
            .modules
            .iter()
            .find(|m| m.active)
            .and_then(|m| m.module_id);
        (rack.active_tab, active_mod)
    };

    // 1. Tab switch: Panel -> Patchbay -> Zones -> Panel.
    let (frame, dl) = render_frame(&app);
    assert_eq!(active_rack(&frame).0, RackTab::Panel);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Rack(RackHit::Tab(RackTab::Patchbay)),
    );
    let (frame, dl) = render_frame(&app);
    assert_eq!(active_rack(&frame).0, RackTab::Patchbay);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Rack(RackHit::Tab(RackTab::Zones)),
    );
    let (frame, dl) = render_frame(&app);
    assert_eq!(active_rack(&frame).0, RackTab::Zones);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Rack(RackHit::Tab(RackTab::Panel)),
    );

    // 2. Module pill select switches Panel to Filter module (module_id 2) and drags 2D FilterHandle.
    let (frame, dl) = render_frame(&app);
    let filter_pill_idx = frame
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Rack(inst) => match &inst.visual {
                RackLensVisualView::Voice(r) => {
                    r.modules.iter().position(|m| m.module_id == Some(2))
                }
                _ => None,
            },
            _ => None,
        })
        .expect("Filter module pill");
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Rack(RackHit::ModulePill(filter_pill_idx)),
    );
    let (frame, dl) = render_frame(&app);
    assert_eq!(active_rack(&frame), (RackTab::Panel, Some(2)));

    let cutoff_addr = ParamRef::Module {
        rack: rack_id,
        zone: 1,
        module: 2,
        param: ModuleParam::Cutoff,
    };
    let reso_addr = ParamRef::Module {
        rack: rack_id,
        zone: 1,
        module: 2,
        param: ModuleParam::Resonance,
    };
    let cutoff_before = app.parameters().read_param_normalized(cutoff_addr).unwrap();
    let reso_before = app.parameters().read_param_normalized(reso_addr).unwrap();
    let filter_handle_hit = dl
        .hits()
        .entries()
        .iter()
        .find_map(|e| {
            matches!(e.target, HitTarget::Rack(RackHit::FilterHandle { .. })).then_some(e.target)
        })
        .expect("focused Filter module must emit RackHit::FilterHandle");
    let filt_res = drag_target(
        &mut ctrl,
        &mut app,
        (&frame, &dl),
        filter_handle_hit,
        [
            dl.hits().find_target(filter_handle_hit).unwrap().clip.w * 0.18,
            -48.0,
        ],
        PointerMods::default(),
        6,
    );
    assert!(filt_res.outcome.changed);
    assert!(app.parameters().read_param_normalized(cutoff_addr).unwrap() > cutoff_before + 0.10);
    assert!(app.parameters().read_param_normalized(reso_addr).unwrap() > reso_before + 0.10);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(
        (app.parameters().read_param_normalized(cutoff_addr).unwrap() - cutoff_before).abs() < 1e-4
    );
    assert!(
        (app.parameters().read_param_normalized(reso_addr).unwrap() - reso_before).abs() < 1e-4
    );

    // Undo restores the filter values but the old panel's tab click has expired.
    let patchbay_tab = HitTarget::Rack(RackHit::Tab(RackTab::Patchbay));
    click_target(
        &mut PointerController::new(),
        &mut app,
        &frame,
        &dl,
        patchbay_tab,
    );
    let (frame, dl) = render_frame(&app);
    assert_eq!(active_rack(&frame).0, RackTab::Panel);

    // Patch the LFO into Filter CV using the current projection.
    click_target(&mut ctrl, &mut app, &frame, &dl, patchbay_tab);
    let (frame, dl) = render_frame(&app);
    assert_eq!(active_rack(&frame).0, RackTab::Patchbay);
    let cables_before = app.document().project().voice_patch(rack_id).unwrap().zones[0]
        .cables
        .len();
    let out_pt = visible_hit_point(
        &dl,
        HitTarget::Rack(RackHit::PatchbayPort {
            module_id: 4,
            is_output: true,
            port_index: None,
        }),
    );
    let in_pt = visible_hit_point(
        &dl,
        HitTarget::Rack(RackHit::PatchbayPort {
            module_id: 2,
            is_output: false,
            port_index: Some(1),
        }),
    );
    let patch_res = ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: out_pt[0],
            from_y: out_pt[1],
            to_x: in_pt[0],
            to_y: in_pt[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
            steps: 8,
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &frame,
        dl.hits(),
    );
    assert!(patch_res.outcome.changed);
    let cables_after = &app.document().project().voice_patch(rack_id).unwrap().zones[0].cables;
    assert_eq!(cables_after.len(), cables_before + 1);
    let added = cables_after.last().unwrap();
    assert_eq!(added.from_module, 4);
    assert_eq!(added.to_module, 2);
    assert_eq!(added.to_port, InPort::Cv);

    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(
        app.document().project().voice_patch(rack_id).unwrap().zones[0]
            .cables
            .len(),
        cables_before
    );

    // 4. Patchbay node double-click jumps straight to that module on the Panel tab.
    let (frame, dl) = render_frame(&app);
    let lfo_node = find_first_entry(&dl, |e| {
        matches!(
            e.target,
            HitTarget::Rack(RackHit::PatchbayNode { module_id: 4, .. })
        )
    });
    double_click_target(&mut ctrl, &mut app, &frame, &dl, lfo_node.target);
    let (after_jump, _) = render_frame(&app);
    assert_eq!(active_rack(&after_jump), (RackTab::Panel, Some(4)));
}

#[test]
fn effect_eq_mid_2d_handle_filter_handle_and_bypass_dispatch() {
    let mut project = Project::demo();
    let base = project.max_id() + 1;
    let eq_id = base;
    let filter_id = base + 1;
    project.master.chain.push(EffectDevice {
        id: eq_id,
        name: "Studio EQ".into(),
        bypassed: false,
        kind: EffectKind::Eq(EqPatch {
            hpf_hz: 60.0,
            low_db: 1.5,
            mid_db: 0.0,
            mid_hz: 1200.0,
            mid_q: 1.4,
            high_db: 1.0,
        }),
    });
    project.master.chain.push(EffectDevice {
        id: filter_id,
        name: "Master Filter".into(),
        bypassed: false,
        kind: EffectKind::Filter(FilterPatch {
            cutoff_hz: 1600.0,
            resonance: 0.3,
            ..FilterPatch::default()
        }),
    });
    let mut app = App::new_in_memory(project, PathBuf::from("effect_dispatch.json")).unwrap();
    if !app.layout().zoomed() {
        app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
    }
    let mut ctrl = PointerController::new();

    // 1. Studio EQ Mid 2D handle atomic drag + single Undo + Bypass toggle.
    app.studio(StudioCommand::OpenEffect(eq_id)).unwrap();
    let (frame, dl) = render_frame(&app);
    let mid_freq = ParamRef::Effect {
        device: eq_id,
        param: EffectParam::MidFreq,
    };
    let mid_gain = ParamRef::Effect {
        device: eq_id,
        param: EffectParam::Mid,
    };
    let freq_before = app.parameters().read_param_normalized(mid_freq).unwrap();
    let gain_before = app.parameters().read_param_normalized(mid_gain).unwrap();

    let eq_res = drag_target(
        &mut ctrl,
        &mut app,
        (&frame, &dl),
        HitTarget::Effect(EffectHit::EqBandHandle(EqBandKind::Mid)),
        {
            let plot = dl
                .hits()
                .find_target(HitTarget::Effect(EffectHit::EqBandHandle(EqBandKind::Mid)))
                .unwrap()
                .clip;
            [plot.w * 0.18, -plot.h * 0.18]
        },
        PointerMods::default(),
        6,
    );
    assert!(eq_res.outcome.changed);
    assert!(app.parameters().read_param_normalized(mid_freq).unwrap() > freq_before + 0.08);
    assert!(app.parameters().read_param_normalized(mid_gain).unwrap() > gain_before + 0.12);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!((app.parameters().read_param_normalized(mid_freq).unwrap() - freq_before).abs() < 1e-4);
    assert!((app.parameters().read_param_normalized(mid_gain).unwrap() - gain_before).abs() < 1e-4);

    // Bypass toggle on EQ.
    assert!(!find_effect_view(&frame).bypassed);
    let (frame, dl) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Effect(EffectHit::BypassToggle),
    );
    let (after_byp, _) = render_frame(&app);
    assert!(find_effect_view(&after_byp).bypassed);

    // 2. Filter cutoff 2D handle drag + single Undo.
    app.studio(StudioCommand::OpenEffect(filter_id)).unwrap();
    let (frame, dl) = render_frame(&app);
    let f_cut = ParamRef::Effect {
        device: filter_id,
        param: EffectParam::Cutoff,
    };
    let f_res = ParamRef::Effect {
        device: filter_id,
        param: EffectParam::Resonance,
    };
    let cut_before = app.parameters().read_param_normalized(f_cut).unwrap();
    let res_before = app.parameters().read_param_normalized(f_res).unwrap();

    let drag_res = drag_target(
        &mut ctrl,
        &mut app,
        (&frame, &dl),
        HitTarget::Effect(EffectHit::FilterCutoffHandle),
        {
            let plot = dl
                .hits()
                .find_target(HitTarget::Effect(EffectHit::FilterCutoffHandle))
                .unwrap()
                .clip;
            [plot.w * 0.18, -plot.h * 0.18]
        },
        PointerMods::default(),
        6,
    );
    assert!(drag_res.outcome.changed);
    assert!(app.parameters().read_param_normalized(f_cut).unwrap() > cut_before + 0.10);
    assert!(app.parameters().read_param_normalized(f_res).unwrap() > res_before + 0.10);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!((app.parameters().read_param_normalized(f_cut).unwrap() - cut_before).abs() < 1e-4);
    assert!((app.parameters().read_param_normalized(f_res).unwrap() - res_before).abs() < 1e-4);
}

#[test]
fn mixer_strip_fader_shift_precision_pan_mute_solo_and_detail_row_dispatch() {
    let mut app = demo_app("mixer_dispatch");
    let ch0_id = app.document().project().racks[0].id;
    let ch0 = RackRef::Rack(ch0_id);
    let ch1 = RackRef::Rack(app.document().project().racks[1].id);
    app.author(cadence_app::RackOp::CreateRack {
        name: "Verb".into(),
        role: RackRole::Return,
        sound: None,
    })
    .unwrap();
    let verb_id = app
        .document()
        .project()
        .racks
        .iter()
        .find(|r| r.name == "Verb")
        .unwrap()
        .id;
    app.author(cadence_app::RackOp::SetRackSend {
        rack: ch0_id,
        target: verb_id,
        amount: Some(0.25),
    })
    .unwrap();
    app.author(cadence_app::RackOp::AddEffect {
        rack: ch0,
        kind: cadence_core::mixer::EffectKindTag::Eq,
    })
    .unwrap();
    app.pointer_drag(cadence_app::pointer::DragOp::SetRackFader {
        rack: ch0,
        norm: 0.50,
    })
    .unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
    if !app.layout().zoomed() {
        app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
    }
    let mut ctrl = PointerController::new();

    // 1. Strip click selects ch1 then back to ch0.
    let (frame, dl) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Mixer(MixerHit::Strip(ch1)),
    );
    let (frame, dl) = render_frame(&app);
    assert_eq!(
        find_mixer_view(&frame).racks[find_mixer_view(&frame).selected_index].rack,
        ch1
    );
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Mixer(MixerHit::Strip(ch0)),
    );
    let (frame, dl) = render_frame(&app);
    assert_eq!(
        find_mixer_view(&frame).racks[find_mixer_view(&frame).selected_index].rack,
        ch0
    );

    // 2. Vertical fader drag (coarse vs Shift fine precision) with single-Undo coalescing.
    let gain_addr = ParamRef::Out {
        rack: ch0,
        param: OutParam::Gain,
    };
    let start_gain = app.parameters().read_param_normalized(gain_addr).unwrap();
    let coarse_res = drag_target(
        &mut ctrl,
        &mut app,
        (&frame, &dl),
        HitTarget::Mixer(MixerHit::Fader(ch0)),
        [0.0, -60.0],
        PointerMods::default(),
        6,
    );
    assert!(coarse_res.outcome.changed);
    let coarse_delta = app.parameters().read_param_normalized(gain_addr).unwrap() - start_gain;
    assert!(
        coarse_delta > 0.20,
        "expected coarse fader raise, got {coarse_delta}"
    );

    // One Undo restores exact starting fader gain.
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!((app.parameters().read_param_normalized(gain_addr).unwrap() - start_gain).abs() < 1e-4);

    let (frame, dl) = render_frame(&app);
    drag_target(
        &mut ctrl,
        &mut app,
        (&frame, &dl),
        HitTarget::Mixer(MixerHit::Fader(ch0)),
        [0.0, -60.0],
        PointerMods {
            shift: true,
            ..PointerMods::default()
        },
        6,
    );
    let fine_delta = app.parameters().read_param_normalized(gain_addr).unwrap() - start_gain;
    let ratio = fine_delta / coarse_delta;
    assert!(
        (ratio - FINE_PRECISION_SCALE).abs() < 0.04,
        "expected Shift fine precision ~0.2x, got {ratio:.3}"
    );
    app.author(cadence_app::HistoryStep::Undo).unwrap();

    // 3. Pan drag right updates pan and coalesces into single Undo.
    let pan_addr = ParamRef::Out {
        rack: ch0,
        param: OutParam::Pan,
    };
    let pan_before = app.parameters().read_param_normalized(pan_addr).unwrap();
    let (frame, dl) = render_frame(&app);
    let pan_res = drag_target(
        &mut ctrl,
        &mut app,
        (&frame, &dl),
        HitTarget::Mixer(MixerHit::Pan(ch0)),
        [48.0, 0.0],
        PointerMods::default(),
        6,
    );
    assert!(pan_res.outcome.changed);
    assert!(app.parameters().read_param_normalized(pan_addr).unwrap() > pan_before + 0.15);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!((app.parameters().read_param_normalized(pan_addr).unwrap() - pan_before).abs() < 1e-4);

    // 4. Mute & Solo clicks.
    let (frame, dl) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Mixer(MixerHit::Mute(ch0)),
    );
    assert!(app.document().flags().rack_muted(ch0));
    let (frame, dl) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Mixer(MixerHit::Solo(ch0)),
    );
    assert!(app.document().flags().rack_solo(ch0));

    // 5. DetailRow Send horizontal drag via FrameView `send_addresses` + single-Undo coalescing.
    let (frame, dl) = render_frame(&app);
    let send_addr = find_mixer_view(&frame)
        .racks
        .iter()
        .find(|c| c.rack == ch0)
        .and_then(|c| c.send_addresses.first().copied())
        .expect("ch0 has a Return send slot");
    let send_before = app
        .parameters()
        .read_param_normalized(send_addr)
        .unwrap_or(0.0);
    let send_res = drag_target(
        &mut ctrl,
        &mut app,
        (&frame, &dl),
        HitTarget::Mixer(MixerHit::DetailRow {
            rack: ch0,
            slot: MixerSlot::Send(0),
        }),
        [60.0, 0.0],
        PointerMods::default(),
        5,
    );
    assert!(send_res.outcome.changed);
    assert!(app.parameters().read_param_normalized(send_addr).unwrap() > send_before + 0.15);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(
        (app.parameters().read_param_normalized(send_addr).unwrap() - send_before).abs() < 1e-4
    );

    // 6. DetailRow Insert double-click opens the FX insert in Effect deck.
    let (frame, dl) = render_frame(&app);
    let insert_target = HitTarget::Mixer(MixerHit::DetailRow {
        rack: ch0,
        slot: MixerSlot::Insert(0),
    });
    double_click_target(&mut ctrl, &mut app, &frame, &dl, insert_target);
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Effect)
    );

    // 7. Effect ControlRow horizontal drag reads `ControlView::address` directly from FrameView.
    let (frame, dl) = render_frame(&app);
    let (row_idx, ctrl_addr) = find_effect_view(&frame)
        .controls
        .iter()
        .enumerate()
        .find_map(|(idx, c)| {
            c.address
                .filter(|_| c.normalized.is_some())
                .map(|a| (idx, a))
        })
        .expect("draggable Effect ControlView with ParamRef");
    let ctrl_before = app.parameters().read_param_normalized(ctrl_addr).unwrap();
    let ctrl_res = drag_target(
        &mut ctrl,
        &mut app,
        (&frame, &dl),
        HitTarget::Effect(EffectHit::ControlRow(row_idx)),
        [60.0, 0.0],
        PointerMods::default(),
        5,
    );
    assert!(ctrl_res.outcome.changed);
    assert!(
        (app.parameters().read_param_normalized(ctrl_addr).unwrap() - ctrl_before).abs() > 0.10
    );
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(
        (app.parameters().read_param_normalized(ctrl_addr).unwrap() - ctrl_before).abs() < 1e-4
    );
}

#[test]
fn sample_waveform_cursor_slice_crop_loop_drags_and_zoom_dispatch() {
    for scale in [0.85, 1.0, 1.50] {
        exercise_sample_gestures(scale);
    }
}

fn sample_app(tmp: &TempDirGuard) -> App {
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
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    app.studio(StudioCommand::GoDeck(cadence_app::layout::DeckKind::Sample))
        .unwrap();
    if !app.layout().zoomed() {
        app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
    }
    app
}

fn exercise_sample_gestures(scale: f32) {
    let tmp = TempDirGuard::new("sample-dispatch");
    let mut app = sample_app(&tmp);
    let mut ctrl = PointerController::new();

    // 1. Waveform canvas click moves sample cursor.
    let (frame, dl) = render_frame_at_scale(&app, scale);
    let wave = dl
        .hits()
        .find_target(HitTarget::Sample(SampleHit::WaveformCanvas))
        .expect("WaveformCanvas hit");
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: wave.bounds.x + wave.bounds.w * 0.65,
            y: wave.bounds.center()[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &frame,
        dl.hits(),
    );
    let (after_click, _) = render_frame_at_scale(&app, scale);
    let smp_click = find_sample_view(&after_click);
    assert!(smp_click.cursor_frame > smp_click.total_frames / 3);

    // 2. Slice flag drag + single-Undo coalescing.
    let (frame, dl) = render_frame_at_scale(&app, scale);
    let slice0_before = find_sample_view(&frame).slices[0].frame;
    let slice_res = drag_target(
        &mut ctrl,
        &mut app,
        (&frame, &dl),
        HitTarget::Sample(SampleHit::SliceFlag(0)),
        [48.0, 0.0],
        PointerMods::default(),
        6,
    );
    assert!(slice_res.outcome.changed);
    let (after_slice, _) = render_frame_at_scale(&app, scale);
    assert!(find_sample_view(&after_slice).slices[0].frame > slice0_before);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    let (after_undo, _) = render_frame_at_scale(&app, scale);
    assert_eq!(find_sample_view(&after_undo).slices[0].frame, slice0_before);

    // 3. Crop start drag + single-Undo coalescing.
    let (frame, dl) = render_frame_at_scale(&app, scale);
    let crop_before = find_sample_view(&frame).sample_start;
    let crop_res = drag_target(
        &mut ctrl,
        &mut app,
        (&frame, &dl),
        HitTarget::Sample(SampleHit::CropStart),
        [40.0, 0.0],
        PointerMods::default(),
        5,
    );
    assert!(crop_res.outcome.changed);
    let (after_crop, _) = render_frame_at_scale(&app, scale);
    assert!(find_sample_view(&after_crop).sample_start > crop_before);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    let (after_undo, _) = render_frame_at_scale(&app, scale);
    assert_eq!(find_sample_view(&after_undo).sample_start, crop_before);

    // 4. Loop start drag + single-Undo coalescing.
    let (frame, dl) = render_frame_at_scale(&app, scale);
    let loop_before = find_sample_view(&frame).loop_start;
    let loop_res = drag_target(
        &mut ctrl,
        &mut app,
        (&frame, &dl),
        HitTarget::Sample(SampleHit::LoopStart),
        [40.0, 0.0],
        PointerMods::default(),
        5,
    );
    assert!(loop_res.outcome.changed);
    let (after_loop, _) = render_frame_at_scale(&app, scale);
    assert!(find_sample_view(&after_loop).loop_start > loop_before);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    let (after_undo, _) = render_frame_at_scale(&app, scale);
    assert_eq!(find_sample_view(&after_undo).loop_start, loop_before);

    // 5. Horizontal & vertical wheel zoom on Sample waveform.
    let (frame, dl) = render_frame_at_scale(&app, scale);
    let h_before = find_sample_view(&frame).zoom;
    let v_before = frame.deck_zoom.sample_v;
    let wave_pt = visible_hit_point(&dl, HitTarget::Sample(SampleHit::WaveformCanvas));
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Wheel {
            x: wave_pt[0],
            y: wave_pt[1],
            delta_x: 0.0,
            delta_y: 3.0,
            mods: PointerMods {
                ctrl: true,
                ..PointerMods::default()
            },
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &frame,
        dl.hits(),
    );
    let (after_h, dl_h) = render_frame_at_scale(&app, scale);
    assert!(find_sample_view(&after_h).zoom > h_before);

    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Wheel {
            x: wave_pt[0],
            y: wave_pt[1],
            delta_x: 0.0,
            delta_y: 3.0,
            mods: PointerMods {
                alt: true,
                ..PointerMods::default()
            },
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &after_h,
        dl_h.hits(),
    );
    let (after_v, _) = render_frame_at_scale(&app, scale);
    assert!(after_v.deck_zoom.sample_v > v_before);
}

#[test]
fn bank_launch_macros_dial_and_signal_graph_cable_and_zoom_dispatch() {
    for scale in [0.85, 1.0, 1.50] {
        exercise_bank_and_graph_gestures(scale);
    }
}

fn exercise_bank_and_graph_gestures(scale: f32) {
    let mut app = demo_app("bank_macros_graph_dispatch");
    if !app.layout().zoomed() {
        app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
    }
    let mut ctrl = PointerController::new();

    // 1. Bank launchpad slot click launches clip cleanly.
    app.studio(StudioCommand::GoDeck(DeckKind::Bank)).unwrap();
    let (frame, dl) = render_frame_at_scale(&app, scale);
    let launch_entry = find_first_entry(&dl, |e| {
        matches!(e.target, HitTarget::Bank(BankHit::LaunchSlot { .. }))
    });
    let launch_res = click_target(&mut ctrl, &mut app, &frame, &dl, launch_entry.target);
    assert!(launch_res.redraw);
    let (after_launch, _) = render_frame_at_scale(&app, scale);
    assert!(
        !after_launch.chrome.status.is_empty(),
        "Bank launch click must update status"
    );

    // 2. Macros dial drag with single-Undo coalescing.
    let macro_addr = ParamRef::Macro { index: 0 };
    app.author(cadence_app::ParamOp::BindMacro {
        index: 0,
        target: ParamRef::Out {
            rack: RackRef::Master,
            param: OutParam::Gain,
        },
        min: 0.2,
        max: 0.8,
    })
    .unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Macros)).unwrap();
    let (frame, dl) = render_frame_at_scale(&app, scale);
    let macro_before = app
        .parameters()
        .read_param_normalized(macro_addr)
        .unwrap_or(0.0);
    let macro_res = drag_target(
        &mut ctrl,
        &mut app,
        (&frame, &dl),
        HitTarget::Macros(MacroHit::Dial(0)),
        [0.0, -72.0],
        PointerMods::default(),
        6,
    );
    assert!(macro_res.outcome.changed);
    assert!(app.parameters().read_param_normalized(macro_addr).unwrap() > macro_before + 0.25);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(
        (app.parameters().read_param_normalized(macro_addr).unwrap() - macro_before).abs() < 1e-4
    );

    // 3. Signal Graph cable click + H/V wheel zoom.
    app.studio(StudioCommand::GoDeck(DeckKind::Graph)).unwrap();
    app.studio(StudioCommand::SetGraphMode(GraphMode::Signal))
        .unwrap();
    let (frame, dl) = render_frame_at_scale(&app, scale);
    // Pick a cable whose source node is not at (0, 0) so we observe both focus movement and cable status.
    let cable_entry = dl
        .hits()
        .entries()
        .iter()
        .rev()
        .find(|e| matches!(e.target, HitTarget::Graph(GraphHit::SignalCable(_))))
        .copied()
        .expect("SignalCable hit");
    let cable_pt = visible_hit_point(&dl, cable_entry.target);
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: cable_pt[0],
            y: cable_pt[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &frame,
        dl.hits(),
    );
    let (after_cable, dl_cable) = render_frame_at_scale(&app, scale);
    assert!(
        after_cable.chrome.status.contains("cable"),
        "expected signal cable selection status, got: {}",
        after_cable.chrome.status
    );

    let canvas_pt = visible_hit_point(&dl_cable, HitTarget::Graph(GraphHit::Canvas));
    let viewport = |frame: &FrameView| {
        frame
            .decks
            .iter()
            .find_map(|slot| match &slot.view {
                DeckView::Graph(view) => Some(view.viewport),
                _ => None,
            })
            .unwrap()
    };
    let gh_before = viewport(&after_cable).horizontal;
    let gv_before = viewport(&after_cable).vertical;
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Wheel {
            x: canvas_pt[0],
            y: canvas_pt[1],
            delta_x: 0.0,
            delta_y: 3.0,
            mods: PointerMods {
                ctrl: true,
                ..PointerMods::default()
            },
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &after_cable,
        dl_cable.hits(),
    );
    let (after_gh, dl_gh) = render_frame_at_scale(&app, scale);
    assert!(viewport(&after_gh).horizontal > gh_before);

    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Wheel {
            x: canvas_pt[0],
            y: canvas_pt[1],
            delta_x: 0.0,
            delta_y: 3.0,
            mods: PointerMods {
                alt: true,
                ..PointerMods::default()
            },
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &after_gh,
        dl_gh.hits(),
    );
    let (after_gv, _) = render_frame_at_scale(&app, scale);
    assert!(viewport(&after_gv).vertical > gv_before);
}

#[test]
fn overlays_preset_browser_tabs_backdrop_isolation_file_hub_finder_and_confirm() {
    let mut app = demo_app("overlay_dispatch");
    let mut ctrl = PointerController::new();

    // Capture the PlayToggle screen coordinate on the base layer before opening any modal.
    assert!(!app.playback().playing());
    let (_, base_dl) = render_frame(&app);
    let play_pt = visible_hit_point(&base_dl, HitTarget::Chrome(ChromeHit::PlayToggle));

    // 1. PresetBrowser category tab click updates active category & live preview.
    let rack0 = app.document().project().voice_racks().next().unwrap().id;
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack0)))
        .unwrap();
    app.studio(cadence_app::StudioCommand::BrowsePresets(
        app.editor()
            .workspace()
            .active_voice_rack(app.document().project()),
    ))
    .unwrap();
    let (frame, dl) = render_frame(&app);
    assert_eq!(
        app.projection(&Default::default())
            .preset_browser()
            .map(|v| v.active_category),
        Some("All")
    );
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Overlay(OverlayHit::Tab(1)),
    );
    assert_eq!(
        app.projection(&Default::default())
            .preset_browser()
            .map(|v| v.active_category),
        Some("Synth")
    );

    // 2. Backdrop click at the exact PlayToggle coordinate dismisses the modal WITHOUT leaking
    //    the click to PlayToggle underneath.
    let (frame, dl) = render_frame(&app);
    assert_eq!(
        dl.hits().hit_test(play_pt[0], play_pt[1]).map(|e| e.target),
        Some(HitTarget::Overlay(OverlayHit::Backdrop)),
        "Overlay backdrop must occlude Chrome PlayToggle behind the modal"
    );
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: play_pt[0],
            y: play_pt[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &frame,
        dl.hits(),
    );
    let (after_dismiss, _) = render_frame(&app);
    assert!(after_dismiss.overlay.is_none());
    assert!(
        !app.playback().playing(),
        "dismissing overlay via Backdrop must never trigger PlayToggle behind it"
    );

    // 3. FileHub `Native Finder · F` ActionButton(0) triggers `Outcome.file_dialog` instead of row 0.
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Quick),
    ))
    .unwrap();
    let (frame, dl) = render_frame(&app);
    let Some(OverlayView::FileHub(hub)) = &frame.overlay else {
        panic!("expected FileHub overlay");
    };
    assert_eq!(hub.actions.len(), 1);
    assert_eq!(hub.actions[0].label, "Native Finder");
    assert_eq!(hub.actions[0].shortcut, "F");
    assert!(
        dl.text_runs().any(|r| r.text.contains("Native Finder · F")),
        "FileHub header button must render label and shortcut badge"
    );
    let finder_res = click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Overlay(OverlayHit::ActionButton(0)),
    );
    assert_eq!(
        finder_res.outcome.file_dialog.unwrap().description(),
        &FileDialogKind::OpenProject
    );
    let (still_open, _) = render_frame(&app);
    assert!(
        matches!(still_open.overlay, Some(OverlayView::FileHub(_))),
        "Native Finder button must keep FileHub open instead of executing Quick row 0"
    );

    // Dismiss FileHub, make project dirty, open Confirm Quit dialog:
    // buttons are ordered [0=Save & Quit (S), 1=Discard & Quit (Y/Enter), 2=Cancel (Esc)].
    app.pointer_overlay(
        app.overlay_stamp()
            .unwrap()
            .respond(cadence_app::pointer::SheetOp::Dismiss),
    )
    .unwrap();
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::SetTempo { bpm: 132.0 },
    })
    .unwrap();
    assert!(app.document().dirty());
    let _ = app.studio(cadence_app::StudioCommand::Quit).unwrap();
    assert!(app.bindings().confirming());

    let (frame, dl) = render_frame(&app);
    let Some(OverlayView::Confirm { buttons, .. }) = &frame.overlay else {
        panic!("expected dirty Quit Confirm overlay");
    };
    let expected = [
        ("Save & Quit", "S"),
        ("Discard & Quit", "Y/Enter"),
        ("Cancel", "Esc"),
    ];
    assert_eq!(buttons.len(), expected.len());
    for (idx, (btn, (label, shortcut))) in buttons.iter().zip(expected).enumerate() {
        assert_eq!(btn.label, label);
        assert_eq!(btn.shortcut, shortcut);
        assert!(
            dl.text_runs().any(|r| r.text.contains(label)),
            "Confirm button {idx} label '{label}' must render"
        );
        assert!(
            dl.text_runs().any(|r| r.text.contains(shortcut)),
            "Confirm button {idx} shortcut '{shortcut}' must render"
        );
    }
    let cancel_res = click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Overlay(OverlayHit::ActionButton(2)),
    );
    assert!(!cancel_res.outcome.quit);
    assert!(!app.bindings().confirming());

    let _ = app.studio(cadence_app::StudioCommand::Quit).unwrap();
    let (frame, dl) = render_frame(&app);
    let discard_res = click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Overlay(OverlayHit::ActionButton(1)),
    );
    assert!(discard_res.outcome.quit);
    assert!(app.document().dirty());

    let _ = app.studio(cadence_app::StudioCommand::Quit).unwrap();
    let (frame, dl) = render_frame(&app);
    let save_res = click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Overlay(OverlayHit::ActionButton(0)),
    );
    assert!(save_res.outcome.quit);
    assert!(!app.document().dirty());
}

#[test]
fn right_click_radial_anchors_without_mutating_toggles() {
    let mut app = demo_app("right_click_dispatch");
    if !app.layout().zoomed() {
        app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
    }
    let mut ctrl = PointerController::new();

    let lane_id = app.document().project().lanes[0].id;
    assert!(!app.document().flags().lane_muted(lane_id));

    let (frame, dl) = render_frame(&app);
    let mute_target = HitTarget::Arrange(ArrangeHit::LaneMute { lane_id });
    let [mx, my] = visible_hit_point(&dl, mute_target);
    let res = ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::RightClick {
            x: mx,
            y: my,
            mods: PointerMods::default(),
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &frame,
        dl.hits(),
    );

    assert!(
        !app.document().flags().lane_muted(lane_id),
        "right-clicking LaneMute must never toggle mute"
    );
    assert_eq!(
        res.radial,
        Some(RadialRequest {
            target: mute_target,
            anchor_x: mx,
            anchor_y: my,
        })
    );
    assert_eq!(ctrl.take_radial_request(), res.radial);
}

#[test]
fn right_click_mixer_radial_petal_drag_scrubs_fader_with_single_undo_and_crown_pops_back() {
    let mut app = demo_app("radial_pointer_scrub");
    app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
    if !app.layout().zoomed() {
        app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
    }
    let mut ctrl = PointerController::new();

    let ch_id = app.document().project().racks[0].id;
    let ch = RackRef::Rack(ch_id);
    let gain_addr = ParamRef::Out {
        rack: ch,
        param: OutParam::Gain,
    };
    let gain_before = app.parameters().read_param_native(gain_addr).unwrap();

    // 1. Right-click on the channel strip opens the anchored Capsule Radial with Sculpt + Action petals together.
    let (frame, dl) = render_frame(&app);
    let strip_target = HitTarget::Mixer(MixerHit::Strip(ch));
    let [sx, sy] = visible_hit_point(&dl, strip_target);
    let rc = ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::RightClick {
            x: sx,
            y: sy,
            mods: PointerMods::default(),
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &frame,
        dl.hits(),
    );
    assert!(rc.radial.is_some());
    assert_eq!(app.bindings().mode_name(), "RADIAL");

    let (frame_root, dl_root) = render_frame(&app);
    let Some(OverlayView::Radial(ref rad_root)) = frame_root.overlay else {
        panic!("expected OverlayView::Radial after right-click");
    };
    assert_eq!(
        rad_root.anchor,
        cadence_app::view::RadialAnchor::Screen([sx, sy])
    );
    assert_eq!(rad_root.petals[0].label, "Fader");
    assert_eq!(rad_root.petals[1].label, "Pan");

    // 2. Hover Action petal 2 (`Toggle Mute`) moves cursor without activating and shows Pointer cursor.
    let mute_entry = dl_root
        .hits()
        .entries()
        .iter()
        .find(|e| {
            e.target == HitTarget::Radial(RadialHit::Petal(2))
                && matches!(e.shape, cadence_gui::hit::HitShape::Rect(_))
        })
        .expect("Toggle Mute capsule rect hit");
    let [item2_x, item2_y] = mute_entry.bounds.center();
    let mv = ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Move {
            x: item2_x,
            y: item2_y,
            mods: PointerMods::default(),
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &frame_root,
        dl_root.hits(),
    );
    assert_eq!(mv.cursor, cadence_gui::pointer::PointerCursorKind::Pointer);
    assert_eq!(
        app.editor()
            .overlays()
            .radial()
            .unwrap()
            .active_ring()
            .unwrap()
            .cursor,
        2
    );

    // 3. Horizontal drag directly on root Fader Sculpt petal (index 0) updates channel gain in ONE Undo step.
    let (frame_sculpt, dl_sculpt) = render_frame(&app);
    let fader_entry = dl_sculpt
        .hits()
        .entries()
        .iter()
        .find(|e| {
            e.target == HitTarget::Radial(RadialHit::Petal(0))
                && matches!(e.shape, cadence_gui::hit::HitShape::Rect(_))
        })
        .expect("Fader Sculpt capsule rect hit");
    let bar_y = fader_entry.bounds.center()[1];
    let from_x = fader_entry.bounds.x + fader_entry.bounds.w * 0.72;
    let to_x = fader_entry.bounds.x + fader_entry.bounds.w * 0.22;

    let drag_res = ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x,
            from_y: bar_y,
            to_x,
            to_y: bar_y,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
            steps: 8,
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &frame_sculpt,
        dl_sculpt.hits(),
    );
    assert!(drag_res.outcome.changed);
    let gain_after_drag = app.parameters().read_param_native(gain_addr).unwrap();
    assert!(
        gain_after_drag < gain_before - 0.1,
        "dragging Fader Sculpt capsule left must lower gain: before={gain_before}, after={gain_after_drag}"
    );

    // 4. Tap `[1]` on the focused Fader Sculpt petal to open its Bind sub-ring, then click Crown to pop back!
    app.press_keys(["1"]).unwrap();
    assert_eq!(app.editor().overlays().radial().unwrap().depth(), 2);
    let (frame_bind, dl_bind) = render_frame(&app);
    let crown_entry = dl_bind
        .hits()
        .find_target(HitTarget::Radial(RadialHit::Crown))
        .expect("Radial Crown hit entry");
    let [cx, cy] = crown_entry.bounds.center();
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: cx,
            y: cy,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &frame_bind,
        dl_bind.hits(),
    );
    assert_eq!(app.editor().overlays().radial().unwrap().depth(), 1);

    // 5. Click empty Chrome backdrop closes the Radial cleanly.
    let (frame_after, dl_after) = render_frame(&app);
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: 12.0,
            y: 12.0,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &frame_after,
        dl_after.hits(),
    );
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert!(app.editor().overlays().radial().is_none());

    // 6. Single Undo restores the exact pre-drag Fader gain (confirming all 8 drag frames
    // coalesced into ONE Undo entry) and leaves nothing further to undo.
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(
        (app.parameters().read_param_native(gain_addr).unwrap() - gain_before).abs() < 1e-4,
        "single Undo must restore pre-drag channel gain"
    );
    assert!(
        !app.author(cadence_app::HistoryStep::Undo).unwrap().changed,
        "no residual undo entries should remain from the coalesced Sculpt petal drag"
    );
}

#[test]
fn record_badges_take_cards_value_canvas_insets_and_double_click_exact_edit() {
    let mut app = demo_app("pointer_surface_completeness");
    let mut ctrl = PointerController::new();

    // 1. Distinct Chrome RecordBadges route to Sample, Take, and Midi decks respectively.
    let (mut frame, _) = render_frame(&app);
    frame.chrome.recording_badge = Some("● REC".into());
    frame.chrome.take_armed = true;
    frame.chrome.midi_recording = true;
    let theme = Theme::from_id(frame.chrome.theme);
    let dl = build_display_list(&frame, VIEWPORT_W, VIEWPORT_H, 1.0, &theme);

    for kind in [DeckKind::Sample, DeckKind::Take, DeckKind::Midi] {
        click_target(
            &mut ctrl,
            &mut app,
            &frame,
            &dl,
            HitTarget::Chrome(ChromeHit::RecordBadge(kind)),
        );
        assert_eq!(app.editor().workspace().focused_deck_kind(), Some(kind));
    }

    // 2. Take deck emits `TakeHit::BarCard`, supporting click, Shift+Click range mark, and double-click keep.
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 48 })
        .unwrap();
    app.live(cadence_app::LiveOp::Play { playing: false })
        .unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Take)).unwrap();
    let (frame, dl) = render_frame(&app);
    assert!(dl
        .hits()
        .find_target(HitTarget::Take(TakeHit::BarCard(0)))
        .is_some());
    assert!(dl
        .hits()
        .find_target(HitTarget::Take(TakeHit::BarCard(2)))
        .is_some());
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Take(TakeHit::BarCard(0)),
    );
    let [b2_x, b2_y] = visible_hit_point(&dl, HitTarget::Take(TakeHit::BarCard(2)));
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: b2_x,
            y: b2_y,
            button: PointerButtonKind::Left,
            mods: PointerMods {
                shift: true,
                ..PointerMods::default()
            },
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &frame,
        dl.hits(),
    );
    let (after_mark, _) = render_frame(&app);
    let take_view = after_mark
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Take(t) => Some(t),
            _ => None,
        })
        .expect("TakeDeckView");
    assert_eq!(take_view.mark_range, Some((0, 2)));

    // 3. Pattern ValueCanvas hit bounds honor the 6px/8px plot inset so drags reach 0% and 100%,
    // and stationary/duplicate step-value drags deduplicate commits.
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Filter Sweep".into()),
        body: NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.5,
            }],
        },
    })
    .unwrap();
    let val_id = app
        .editor()
        .workspace()
        .selection()
        .node()
        .expect("created Values node selected");
    let (frame, dl) = render_frame(&app);
    let canvas = dl
        .hits()
        .find_target(HitTarget::Pattern(PatternHit::ValueCanvas))
        .expect("ValueCanvas hit");
    // 1-step drag from inside top to exact top inset reaches 1.0 (100%) without min-4 clamping.
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: canvas.bounds.x + 4.0,
            from_y: canvas.bounds.y + 12.0,
            to_x: canvas.bounds.x + 4.0,
            to_y: canvas.bounds.y,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
            steps: 1,
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &frame,
        dl.hits(),
    );
    // Drag to exact bottom inset reaches 0.0 (0%).
    let (frame, dl) = render_frame(&app);
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: canvas.bounds.right() - 4.0,
            from_y: canvas.bounds.bottom() - 12.0,
            to_x: canvas.bounds.right() - 4.0,
            to_y: canvas.bounds.bottom(),
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
            steps: 1,
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &frame,
        dl.hits(),
    );
    let NodeBody::Values { points, .. } = &app.document().project().node(val_id).unwrap().body
    else {
        panic!("expected values node");
    };
    let v0 = points
        .iter()
        .find(|p| p.step == 0)
        .expect("step 0 point")
        .value;
    let v15 = points
        .iter()
        .find(|p| p.step == 15)
        .expect("step 15 point")
        .value;
    assert!((v0 - 1.0).abs() < 1e-4, "expected 100%, got {v0}");
    assert!(v15.abs() < 1e-4, "expected 0% at bottom inset, got {v15}");

    // 4. Double-click on Mixer Fader, Macro Dial, and Rack FilterHandle opens exact ValueInput (`=`).
    app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
    let (frame, dl) = render_frame(&app);
    let ch0 = find_mixer_view(&frame).racks[0].rack;
    double_click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Mixer(MixerHit::Fader(ch0)),
    );
    assert!(matches!(
        render_frame(&app).0.overlay,
        Some(OverlayView::ValueInput(_))
    ));
    app.press_keys(["Esc"]).unwrap();

    app.studio(StudioCommand::GoDeck(DeckKind::Macros)).unwrap();
    let (frame, dl) = render_frame(&app);
    double_click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Macros(MacroHit::Dial(0)),
    );
    assert!(matches!(
        render_frame(&app).0.overlay,
        Some(OverlayView::ValueInput(_))
    ));
    app.press_keys(["Esc"]).unwrap();

    let rack_id = app.document().project().voice_racks().next().unwrap().id;
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    let (frame, dl) = render_frame(&app);
    if let Some(fh_target) = dl.hits().entries().iter().find_map(|e| {
        matches!(e.target, HitTarget::Rack(RackHit::FilterHandle { .. })).then_some(e.target)
    }) {
        double_click_target(&mut ctrl, &mut app, &frame, &dl, fh_target);
        assert!(matches!(
            render_frame(&app).0.overlay,
            Some(OverlayView::ValueInput(_))
        ));
        app.press_keys(["Esc"]).unwrap();
    }
}

#[test]
fn rack_quick_module_cards_header_focus_direct_2d_handle_drag_and_effect_semantic_pods() {
    let mut app = demo_app("rack_quick_cards_and_pods");
    let mut ctrl = PointerController::new();
    let rack_id = app.document().project().voice_racks().next().unwrap().id;

    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    if !app.layout().zoomed() {
        app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
    }
    app.studio(StudioCommand::SetRackTab(RackTab::Panel))
        .unwrap();
    app.view(cadence_app::Cursor::Panel(0)).unwrap();

    let (frame_quick, dl_quick) = render_frame(&app);
    assert_eq!(dl_quick.current_clip(), dl_quick.viewport);

    // 1. Quick Strip emits per-module `FilterHandle { module_id: Some(_) }` and `EnvPoint { module_id: Some(_), .. }`
    //    inside their respective cards, and dragging the Filter card's 2D handle mutates Cutoff & Resonance in 1 Undo step!
    let filter_entry = find_first_entry(&dl_quick, |e| {
        matches!(
            e.target,
            HitTarget::Rack(RackHit::FilterHandle { module_id: Some(_) })
        )
    });
    let HitTarget::Rack(RackHit::FilterHandle {
        module_id: Some(filter_mod_id),
    }) = filter_entry.target
    else {
        unreachable!();
    };
    assert!(
        dl_quick.hits().entries().iter().any(|e| matches!(
            e.target,
            HitTarget::Rack(RackHit::EnvPoint {
                module_id: Some(_),
                ..
            })
        )),
        "Quick Strip Envelope card must emit direct-manipulation RackHit::EnvPoint handles"
    );

    let zone_id = app.document().project().voice_patch(rack_id).unwrap().zones[0].id;
    let cutoff_addr = ParamRef::from_voice(
        rack_id,
        cadence_core::params::InstrumentParam::Module {
            zone: zone_id,
            module: filter_mod_id,
            param: ModuleParam::Cutoff,
        },
    );
    let cutoff_before = app.parameters().read_param_normalized(cutoff_addr).unwrap();
    let proj_before_filter = app.document().project().clone();
    let drag_res = drag_target(
        &mut ctrl,
        &mut app,
        (&frame_quick, &dl_quick),
        filter_entry.target,
        [28.0, -18.0],
        PointerMods::default(),
        6,
    );
    assert!(drag_res.outcome.changed);
    assert!(
        (app.parameters().read_param_normalized(cutoff_addr).unwrap() - cutoff_before).abs() > 1e-3,
        "dragging Quick Strip Filter card 2D handle must update that module's Cutoff"
    );
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(
        app.document().project(),
        &proj_before_filter,
        "6-step Quick card FilterHandle drag must coalesce into 1 Undo commit"
    );

    // 2. Clicking a Quick card header (`RackHit::ModulePill(1)`) switches directly into that focused module's tab,
    //    rendering labeled semantic pods (`WAVE & PITCH`, `PATCH SENDS & ROUTING`, etc.)!
    let (frame_quick2, dl_quick2) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame_quick2,
        &dl_quick2,
        HitTarget::Rack(RackHit::ModulePill(1)),
    );
    let (_, dl_focused) = render_frame(&app);
    let focused_texts: Vec<&str> = dl_focused
        .base
        .texts
        .iter()
        .map(|t| t.text.as_str())
        .collect();
    assert!(
        focused_texts
            .iter()
            .any(|t| *t == "WAVE & PITCH" || *t == "FILTER" || *t == "ENVELOPE"),
        "focused Rack module must render uppercase semantic pod captions, got {focused_texts:?}"
    );
    assert!(
        focused_texts.contains(&"PATCH SENDS & ROUTING"),
        "focused Rack module with outgoing cables must render right-side PATCH SENDS & ROUTING pod"
    );

    // 3. Multi-control Insert Effect renders labeled semantic pods (`TIMING & FEEDBACK`, `MOD & MIX`).
    let rack_ref = RackRef::Rack(app.document().project().racks[0].id);
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::AddEffect {
            rack: rack_ref,
            index: None,
            device: EffectDevice::delay(950),
        },
    })
    .unwrap();
    app.studio(StudioCommand::OpenEffect(950)).unwrap();
    let (_, dl_fx) = render_frame(&app);
    let fx_texts: Vec<&str> = dl_fx.base.texts.iter().map(|t| t.text.as_str()).collect();
    assert!(
        fx_texts.contains(&"TIMING & FEEDBACK") && fx_texts.contains(&"MODE & MIX"),
        "Delay Effect deck must render TIMING & FEEDBACK and MODE & MIX semantic pods, got {fx_texts:?}"
    );
    if app.layout().zoomed() {
        app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
    }
}

#[test]
fn fractional_wheel_accumulator_dominant_axis_deadzone_dual_live_bank_and_single_click_sheets() {
    use std::time::{Duration, Instant};

    let mut app = demo_app("wheel_deadzone_and_dual_bank");
    let mut ctrl = PointerController::new();
    let t0 = Instant::now();

    // 1. Fractional wheel accumulator + 2.2:1 dominant-axis trackpad deadzone on zoomed Arrange.
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    app.view(ViewportOp::ZoomDeckHorizontal {
        target: ViewportTarget::active(DeckKind::Arrange),
        factor: 4.0 / app.editor().workspace().score_state().zoom,
        anchor: None,
    })
    .unwrap(); // 4 visible bars on 16-bar demo song
    let (frame_arr, dl_arr) = render_frame(&app);
    let [ax, ay] = visible_hit_point(&dl_arr, HitTarget::Arrange(ArrangeHit::TimelineBody));
    let cursor_step0 = app.editor().workspace().arrange().step;

    // Two `0.4` horizontal packets accumulate to `0.8` (< 1.0 -> zero step jump), third `0.4` crosses `1.0` -> 1 bar pan!
    for i in 0..2 {
        ctrl.handle_event_at(
            t0 + Duration::from_millis(i * 16),
            PointerEvent::Wheel {
                x: ax,
                y: ay,
                delta_x: -0.4,
                delta_y: 0.0,
                mods: PointerMods::default(),
            },
            &mut app,
            &frame_arr,
            dl_arr.hits(),
        );
        assert_eq!(
            app.editor().workspace().score_state().viewport_start_step,
            0
        );
    }
    ctrl.handle_event_at(
        t0 + Duration::from_millis(32),
        PointerEvent::Wheel {
            x: ax,
            y: ay,
            delta_x: -0.4,
            delta_y: 0.0,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame_arr,
        dl_arr.hits(),
    );
    assert_eq!(
        app.editor().workspace().score_state().viewport_start_step,
        16,
        "0.4 + 0.4 + 0.4 fractional wheel packets must cross 1.0 once (advancing 1 bar = 16 steps)"
    );
    assert_eq!(app.editor().workspace().arrange().step, cursor_step0);

    // Pause > 450ms resets the remaining `0.2` fractional accumulator so a fresh `0.85` does NOT cross `1.0`!
    let t_after_pause = t0 + Duration::from_millis(600);
    ctrl.handle_event_at(
        t_after_pause,
        PointerEvent::Wheel {
            x: ax,
            y: ay,
            delta_x: -0.85,
            delta_y: 0.0,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame_arr,
        dl_arr.hits(),
    );
    assert_eq!(
        app.editor().workspace().score_state().viewport_start_step,
        16,
        "stale fractional wheel remainder must reset after a >400ms gesture pause"
    );

    // Dominant-axis deadzone (`|dx| = 3.0 > 2.2 * |dy| = 2.2 * 1.0`): zeroes vertical `dy` micro-jitter!
    let lane_scroll0 = app.editor().workspace().score_state().lane_scroll;
    ctrl.handle_event_at(
        t_after_pause + Duration::from_millis(1200),
        PointerEvent::Wheel {
            x: ax,
            y: ay,
            delta_x: -3.0,
            delta_y: -1.0,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame_arr,
        dl_arr.hits(),
    );
    assert!(app.editor().workspace().score_state().viewport_start_step > 16);
    assert_eq!(
        app.editor().workspace().score_state().lane_scroll,
        lane_scroll0,
        "2.2:1 dominant-axis deadzone must suppress vertical micro-jitter during a horizontal swipe"
    );

    // 2. Dual-live Bank emits `SectionsPane`, `LaunchPane`, and `MaterialPane` simultaneously with
    //    zero `⌥` prefix clutter, and wheel scrolling over `MaterialPane` pans `bank_material_scroll`
    //    without mutating `selected_node`!
    app.studio(StudioCommand::GoDeck(DeckKind::Bank)).unwrap();
    let sel_node0 = app.editor().workspace().selection().node();
    let (frame_bank, dl_bank) = render_frame(&app);
    assert!(
        dl_bank
            .hits()
            .find_target(HitTarget::Bank(BankHit::SectionsPane))
            .is_some()
            && dl_bank
                .hits()
                .find_target(HitTarget::Bank(BankHit::LaunchPane))
                .is_some()
            && dl_bank
                .hits()
                .find_target(HitTarget::Bank(BankHit::MaterialPane))
                .is_some(),
        "dual-live Bank must emit SectionsPane, LaunchPane, and MaterialPane hit regions simultaneously"
    );
    assert!(
        dl_bank.base.texts.iter().all(|t| !t.text.contains('⌥'))
            && dl_arr.base.texts.iter().all(|t| !t.text.contains('⌥')),
        "Arrange and Bank headers/pills must render cleanly without `⌥` chord prefixes"
    );
    let mat_bounds = dl_bank
        .hits()
        .find_target(HitTarget::Bank(BankHit::MaterialPane))
        .unwrap()
        .bounds;
    ctrl.handle_event_at(
        t_after_pause + Duration::from_millis(2400),
        PointerEvent::Wheel {
            x: mat_bounds.center()[0],
            y: mat_bounds.center()[1],
            delta_x: 0.0,
            delta_y: -2.0,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame_bank,
        dl_bank.hits(),
    );
    assert_eq!(app.editor().workspace().bank().material_scroll(), 2);
    assert_eq!(app.editor().workspace().selection().node(), sel_node0);

    // 3. 1-click direct row activation across Settings, Song Properties, File Hub Export, Devices, and Empty Sample,
    //    plus a shortcut-free Action Palette header.
    app.press_keys(["`"]).unwrap();
    let (_, dl_pal) = render_frame(&app);
    assert!(
        dl_pal
            .overlay
            .texts
            .iter()
            .any(|t| t.text == "ACTION PALETTE"),
        "Palette heading identifies the active overlay"
    );
    assert!(
        dl_pal
            .overlay
            .texts
            .iter()
            .all(|t| !t.text.contains("Ctrl+Shift+P") && !t.text.contains("Cmd+K")),
        "Palette shortcuts belong on the relevant commands"
    );
    app.press_keys(["Esc"]).unwrap();

    app.press_keys(["Ctrl+,"]).unwrap(); // Settings
    let (f_set, dl_set) = render_frame(&app);
    let theme_before = f_set.chrome.theme;
    // Row 0 in Settings is Theme -> 1 single click cycles it directly!
    click_target(
        &mut ctrl,
        &mut app,
        &f_set,
        &dl_set,
        HitTarget::Overlay(OverlayHit::Row(0)),
    );
    assert_ne!(
        render_frame(&app).0.chrome.theme,
        theme_before,
        "1 single click on Settings Theme row must cycle theme immediately"
    );
    app.press_keys(["Esc"]).unwrap();

    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Export),
    ))
    .unwrap();
    let (f_exp, dl_exp) = render_frame(&app);
    let mode_val_before = match &f_exp.overlay {
        Some(OverlayView::FileHub(fh)) => fh.rows[0].value.clone(),
        other => panic!("expected FileHub Export, got {other:?}"),
    };
    click_target(
        &mut ctrl,
        &mut app,
        &f_exp,
        &dl_exp,
        HitTarget::Overlay(OverlayHit::Row(0)),
    );
    let mode_val_after = match &render_frame(&app).0.overlay {
        Some(OverlayView::FileHub(fh)) => fh.rows[0].value.clone(),
        other => panic!("expected FileHub Export, got {other:?}"),
    };
    assert_ne!(
        mode_val_after, mode_val_before,
        "1 single click on File Hub Export Mode row must cycle export mode immediately"
    );
    app.press_keys(["Esc"]).unwrap();

    app.studio(StudioCommand::GoDeck(DeckKind::Midi)).unwrap();
    let (f_dev, dl_dev) = render_frame(&app);
    assert!(dl_dev
        .hits()
        .find_target(HitTarget::Devices(DevicesHit::Row(1)))
        .is_some());
    click_target(
        &mut ctrl,
        &mut app,
        &f_dev,
        &dl_dev,
        HitTarget::Devices(DevicesHit::Row(1)),
    );
    assert!(
        render_frame(&app).0.overlay.is_some()
            || app.editor().workspace().focused_deck_kind() == Some(DeckKind::Midi),
        "1 single click on a Devices row must activate it directly"
    );
    if render_frame(&app).0.overlay.is_some() {
        app.press_keys(["Esc"]).unwrap();
    }

    // Empty Sampler module on Sample deck emits clickable `SampleHit::Browse` button!
    app.author(cadence_app::RackOp::CreateRack {
        name: "EmptySmp".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Sampler {
            path: None,
            label: None,
        }),
    })
    .unwrap();
    let empty_id = app
        .document()
        .project()
        .racks
        .iter()
        .find(|r| r.name == "EmptySmp")
        .unwrap()
        .id;
    app.studio(StudioCommand::OpenRack(RackRef::Rack(empty_id)))
        .unwrap();
    app.studio(StudioCommand::GoDeck(cadence_app::layout::DeckKind::Sample))
        .unwrap();
    let (f_smp, dl_smp) = render_frame(&app);
    assert!(
        dl_smp
            .hits()
            .find_target(HitTarget::Sample(SampleHit::Browse))
            .is_some(),
        "empty Sample deck must render clickable `Browse Samples…` button"
    );
    click_target(
        &mut ctrl,
        &mut app,
        &f_smp,
        &dl_smp,
        HitTarget::Sample(SampleHit::Browse),
    );
    assert!(
        matches!(render_frame(&app).0.overlay, Some(OverlayView::Browser(_))),
        "clicking `SampleHit::Browse` must open the Sample Browser overlay directly"
    );
    app.press_keys(["Esc"]).unwrap();
}

#[test]
fn dwell_free_radial_center_cancel_subring_center_back_right_click_pop_and_sculpt_bind() {
    use std::time::{Duration, Instant};

    let mut app = demo_app("dwell_free_radial_mechanics");
    app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
    let ch0 = RackRef::Rack(app.document().project().racks[0].id);
    let gain_addr = ParamRef::Out {
        rack: ch0,
        param: OutParam::Gain,
    };
    let gain_before = app.parameters().read_param_normalized(gain_addr).unwrap();

    let (frame0, dl0) = render_frame(&app);
    let [sx, sy] = visible_hit_point(&dl0, HitTarget::Mixer(MixerHit::Strip(ch0)));

    let mut ctrl = PointerController::new();
    let t0 = Instant::now();

    // 1. Right-Down opens Mixer Pie; sweeping across Sculpt petal 0 and sub-ring petal (`FX & Sends ▸`)
    //    over 600ms NEVER mutates gain and NEVER auto-dives into the sub-ring!
    ctrl.handle_event_at(
        t0,
        PointerEvent::ButtonDown {
            x: sx,
            y: sy,
            button: PointerButtonKind::Right,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame0,
        dl0.hits(),
    );
    assert_eq!(app.editor().overlays().radial().unwrap().depth(), 1);
    let (f_rad, dl_rad) = render_frame(&app);
    let OverlayView::Radial(rv0) = f_rad.overlay.as_ref().unwrap() else {
        panic!("expected Radial overlay");
    };
    let sub_idx = rv0
        .petals
        .iter()
        .position(|p| {
            matches!(
                p.kind,
                cadence_app::view::RadialPetalKindView::SubRing { .. }
            )
        })
        .expect("sub-ring petal on Mixer pie");
    let [p0x, p0y] = dl_rad
        .hits()
        .find_target(HitTarget::Radial(RadialHit::Petal(0)))
        .unwrap()
        .bounds
        .center();
    let [psx, psy] = dl_rad
        .hits()
        .find_target(HitTarget::Radial(RadialHit::Petal(sub_idx)))
        .unwrap()
        .bounds
        .center();

    // Sweep across Sculpt petal 0, dwell 250ms, sweep across sub-ring petal `sub_idx`, dwell 350ms:
    for (dt_ms, px, py) in [
        (30, p0x, p0y),
        (280, p0x + 24.0, p0y),
        (320, psx, psy),
        (680, psx + 6.0, psy),
    ] {
        ctrl.handle_event_at(
            t0 + Duration::from_millis(dt_ms),
            PointerEvent::Move {
                x: px,
                y: py,
                mods: PointerMods::default(),
            },
            &mut app,
            &f_rad,
            dl_rad.hits(),
        );
    }
    assert_eq!(
        app.editor().overlays().radial().unwrap().depth(),
        1,
        "hovering a `▸` sub-ring petal for >350ms must never auto-dive without release or Left-Click"
    );
    assert!(
        (app.parameters().read_param_normalized(gain_addr).unwrap() - gain_before).abs() < 1e-6,
        "sweeping across a Sculpt petal while holding Right-Button must never scrub gain"
    );

    // 2. Return cursor inside `< 18px` hollow focal center on root ring: petal highlight clears
    //    (`selected == None`) and releasing Right-Button cancels & closes cleanly!
    let center_cancel = dl_rad
        .hits()
        .find_target(HitTarget::Radial(RadialHit::CenterCancel))
        .expect("root ring must emit RadialHit::CenterCancel inside <18px focal center");
    let [ccx, ccy] = center_cancel.shape.anchor_point();
    ctrl.handle_event_at(
        t0 + Duration::from_millis(720),
        PointerEvent::Move {
            x: ccx,
            y: ccy,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_rad,
        dl_rad.hits(),
    );
    let (f_center, dl_center) = render_frame(&app);
    let OverlayView::Radial(rv_center) = f_center.overlay.as_ref().unwrap() else {
        panic!("expected Radial overlay");
    };
    assert_eq!(
        rv_center.selected, None,
        "moving inside <18px root focal center must clear petal highlight"
    );
    ctrl.handle_event_at(
        t0 + Duration::from_millis(740),
        PointerEvent::ButtonUp {
            x: ccx,
            y: ccy,
            button: PointerButtonKind::Right,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_center,
        dl_center.hits(),
    );
    assert!(
        app.editor().overlays().radial().is_none(),
        "releasing Right-Button inside <18px root focal center must cancel and close the pie"
    );

    // 3. Re-open Mixer pie, aim at `sub_idx` (`▸`), and release Right-Button -> opens sub-ring & stays open!
    let t1 = t0 + Duration::from_secs(1);
    ctrl.handle_event_at(
        t1,
        PointerEvent::ButtonDown {
            x: sx,
            y: sy,
            button: PointerButtonKind::Right,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame0,
        dl0.hits(),
    );
    let (f_rad2, dl_rad2) = render_frame(&app);
    let [psx2, psy2] = dl_rad2
        .hits()
        .find_target(HitTarget::Radial(RadialHit::Petal(sub_idx)))
        .unwrap()
        .bounds
        .center();
    ctrl.handle_event_at(
        t1 + Duration::from_millis(20),
        PointerEvent::Move {
            x: psx2,
            y: psy2,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_rad2,
        dl_rad2.hits(),
    );
    ctrl.handle_event_at(
        t1 + Duration::from_millis(40),
        PointerEvent::ButtonUp {
            x: psx2,
            y: psy2,
            button: PointerButtonKind::Right,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_rad2,
        dl_rad2.hits(),
    );
    assert_eq!(
        app.editor().overlays().radial().unwrap().depth(),
        2,
        "releasing Right-Button on a `▸` petal must enter the child sub-ring and keep the pie open"
    );

    // Sub-ring emits clickable circular `[←]` CenterBack button AND Crown `[←]` hit rect, and clean footer hint!
    let (f_sub, dl_sub) = render_frame(&app);
    assert!(dl_sub
        .hits()
        .find_target(HitTarget::Radial(RadialHit::CenterBack))
        .is_some());
    assert!(dl_sub
        .hits()
        .find_target(HitTarget::Radial(RadialHit::Crown))
        .is_some());
    assert!(
        dl_sub
            .overlay
            .texts
            .iter()
            .all(|t| !t.text.contains("Bksp")),
        "radial sub-ring must not render `Bksp` keyboard hints"
    );

    // Click `CenterBack` -> pops 1 level up while keeping pie open!
    click_target(
        &mut ctrl,
        &mut app,
        &f_sub,
        &dl_sub,
        HitTarget::Radial(RadialHit::CenterBack),
    );
    assert_eq!(app.editor().overlays().radial().unwrap().depth(), 1);

    // Left-Click `sub_idx` (`▸`) to re-enter sub-ring, then Right-Click inside sub-ring -> pops 1 level up!
    let (f_root, dl_root) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &f_root,
        &dl_root,
        HitTarget::Radial(RadialHit::Petal(sub_idx)),
    );
    assert_eq!(app.editor().overlays().radial().unwrap().depth(), 2);
    let (f_sub2, dl_sub2) = render_frame(&app);
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: sx + 30.0,
            y: sy + 30.0,
            button: PointerButtonKind::Right,
            mods: PointerMods::default(),
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &f_sub2,
        dl_sub2.hits(),
    );
    assert_eq!(
        app.editor().overlays().radial().unwrap().depth(),
        1,
        "Right-Click inside an open sub-ring must pop 1 level up"
    );

    // Right-Click on `Sculpt` slider petal 0 opens its `BIND ·` sub-ring (`Macro / MIDI / Curve`)!
    let (f_root2, dl_root2) = render_frame(&app);
    let [b0x, b0y] = visible_hit_point(&dl_root2, HitTarget::Radial(RadialHit::Petal(0)));
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: b0x,
            y: b0y,
            button: PointerButtonKind::Right,
            mods: PointerMods::default(),
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &f_root2,
        dl_root2.hits(),
    );
    assert_eq!(app.editor().overlays().radial().unwrap().depth(), 2);
    let (f_bind, _) = render_frame(&app);
    let OverlayView::Radial(rv_bind) = f_bind.overlay.as_ref().unwrap() else {
        panic!("expected Bind sub-ring");
    };
    assert!(
        rv_bind.title.contains("BIND ·"),
        "Right-Click on a Sculpt petal must open its BIND sub-ring, got {}",
        rv_bind.title
    );
}

#[test]
fn shift_drag_marquee_overlay_multi_note_and_multi_placement_drag_and_alt_duplicate() {
    let mut app = demo_app("marquee_and_multi_drag");
    let mut ctrl = PointerController::new();
    let shift_mods = PointerMods {
        shift: true,
        ..PointerMods::default()
    };
    let alt_mods = PointerMods {
        alt: true,
        ..PointerMods::default()
    };

    // 1. `Shift + Left-Drag` on a 1D rotary dial STILL runs `0.1×` fine-precision scrub (never marquee!).
    let rack_id = app.document().project().voice_racks().next().unwrap().id;
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    let (f_rack, dl_rack) = render_frame(&app);
    let iv_controls = &f_rack
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Rack(iv) => Some(iv),
            _ => None,
        })
        .unwrap()
        .controls;
    let dial_entry = find_first_entry(&dl_rack, |e| match e.target {
        HitTarget::Rack(RackHit::ControlRow(idx)) => iv_controls
            .get(idx)
            .is_some_and(|c| !c.discrete && c.address.is_some()),
        _ => false,
    });
    let HitTarget::Rack(RackHit::ControlRow(ctrl_idx)) = dial_entry.target else {
        unreachable!();
    };
    let dial_addr = iv_controls[ctrl_idx]
        .address
        .expect("ParamRef on continuous Rack dial");
    app.pointer_drag(cadence_app::pointer::DragOp::SetParamNormalized {
        address: dial_addr,
        norm: 0.5,
    })
    .unwrap();
    let (f_rack, dl_rack) = render_frame(&app);
    drag_target(
        &mut ctrl,
        &mut app,
        (&f_rack, &dl_rack),
        dial_entry.target,
        [0.0, -40.0],
        shift_mods,
        4,
    );
    let fine_delta = (app.parameters().read_param_normalized(dial_addr).unwrap() - 0.5).abs();
    assert!(
        fine_delta > 0.005 && fine_delta < 0.06,
        "Shift + Left-Drag on a rotary dial must stay 0.1× fine-precision scrub, got delta={fine_delta}"
    );

    // 2. Pattern `Notes`: `Shift + Left-Press + Move` promotes `MarqueeSelect`, emits live translucent
    //    marquee box + outline quads in `draw_pointer_overlays`, and selects notes inside the rubber-band!
    let notes_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Notes { .. }))
        .unwrap()
        .id;
    app.view(cadence_app::ViewOp::SelectNode { node: notes_id })
        .unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
        .unwrap();
    let (f_pat, mut dl_pat) = render_frame(&app);
    let roll_bounds = dl_pat
        .hits()
        .find_target(HitTarget::Pattern(PatternHit::PianoRollBody))
        .expect("PianoRollBody hit")
        .bounds;
    let x0 = roll_bounds.x + 6.0;
    let y0 = roll_bounds.y + 6.0;
    let x1 = roll_bounds.x + roll_bounds.w * 0.65;
    let y1 = roll_bounds.bottom() - 6.0;

    ctrl.handle_event(
        PointerEvent::ButtonDown {
            x: x0,
            y: y0,
            button: PointerButtonKind::Left,
            mods: shift_mods,
        },
        &mut app,
        &f_pat,
        dl_pat.hits(),
    );
    ctrl.handle_event(
        PointerEvent::Move {
            x: x1,
            y: y1,
            mods: shift_mods,
        },
        &mut app,
        &f_pat,
        dl_pat.hits(),
    );
    assert!(
        ctrl.is_dragging(),
        "Shift + Left-Drag on PianoRollBody must promote MarqueeSelect"
    );
    let float_quads_before = dl_pat.base_float.quads.len();
    let theme = Theme::from_id(f_pat.chrome.theme);
    ctrl.draw_pointer_overlays(&mut dl_pat, &theme);
    assert_eq!(dl_pat.current_clip(), dl_pat.viewport);
    assert!(
        dl_pat.base_float.quads.len() > float_quads_before,
        "active MarqueeSelect must render its SDF translucent fill + 1px accent outline quad on base_float"
    );
    ctrl.handle_event(
        PointerEvent::ButtonUp {
            x: x1,
            y: y1,
            button: PointerButtonKind::Left,
            mods: shift_mods,
        },
        &mut app,
        &f_pat,
        dl_pat.hits(),
    );
    let sel_notes_before_drag = app
        .editor()
        .workspace()
        .pattern_selection()
        .selected_notes
        .clone();
    assert!(
        sel_notes_before_drag.len() >= 2,
        "marquee sweep across PianoRollBody must select >= 2 notes, got {sel_notes_before_drag:?}"
    );

    // Plain `Left-Drag` on one of the already-selected `NoteBar`s moves the entire group together in 1 Undo step!
    let (f_pat_sel, dl_pat_sel) = render_frame(&app);
    let &(first_step, first_midi) = sel_notes_before_drag.iter().next().unwrap();
    let note_hit = find_first_entry(&dl_pat_sel, |e| {
        matches!(
            e.target,
            HitTarget::Pattern(PatternHit::NoteBar { step, midi, .. })
                if step == first_step && midi == first_midi
        )
    });
    let vis_steps = find_pattern_view(&f_pat_sel).page_steps.max(1) as f32;
    let step_w = roll_bounds.w / vis_steps;
    let proj_before_note_move = app.document().project().clone();
    drag_target(
        &mut ctrl,
        &mut app,
        (&f_pat_sel, &dl_pat_sel),
        note_hit.target,
        [step_w, 0.0],
        PointerMods::default(),
        4,
    );
    let moved_notes = app
        .editor()
        .workspace()
        .pattern_selection()
        .selected_notes
        .clone();
    assert_ne!(moved_notes, sel_notes_before_drag);
    assert_eq!(moved_notes.len(), sel_notes_before_drag.len());
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(
        app.document().project(),
        &proj_before_note_move,
        "multi-note Left-Drag must coalesce into 1 atomic Undo step"
    );

    // 3. Arrange: `Shift + Left-Drag` across 2 lanes selects placements across both lanes, and
    //    `Alt + Left-Drag` on a selected placement duplicates the multi-lane group atomically!
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::SetBars { bars: 32 },
    })
    .unwrap();
    let (f_arr, dl_arr) = render_frame(&app);
    let tl = dl_arr
        .hits()
        .find_target(HitTarget::Arrange(ArrangeHit::TimelineBody))
        .expect("Arrange TimelineBody");
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: tl.bounds.x + tl.bounds.w * 0.30,
            from_y: tl.bounds.y + 8.0,
            to_x: tl.bounds.x + tl.bounds.w * 0.45,
            to_y: tl.bounds.y + 96.0,
            button: PointerButtonKind::Left,
            mods: shift_mods,
            steps: 4,
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &f_arr,
        dl_arr.hits(),
    );
    let sel_pl_count = app.editor().workspace().arrange().selection().ids().len();
    assert!(
        sel_pl_count >= 2,
        "Shift + Left-Drag across 2 Arrange lanes must select >= 2 placements, got {sel_pl_count}"
    );
    let first_sel_pid = app
        .editor()
        .workspace()
        .arrange()
        .selection()
        .ids()
        .next()
        .unwrap();
    let (f_arr_sel, dl_arr_sel) = render_frame(&app);
    assert!(
        find_arrange_view(&f_arr_sel)
            .lanes
            .iter()
            .flat_map(|l| &l.placements)
            .filter(|p| p.selected)
            .count()
            >= 2,
        "ArrangeDeckView must mark all marquee-selected placements with `selected == true`"
    );
    let pl_entry = find_first_entry(&dl_arr_sel, |e| {
        matches!(
            e.target,
            HitTarget::Arrange(ArrangeHit::Placement { placement_id, .. })
                if placement_id == first_sel_pid
        )
    });
    // Arrange viewport at zoom=1.0 frames 16 bars across `tl.bounds.w`, so `0.75 * w` = +12 bars (+192 steps) into empty bars 17..29!
    let bar17_dx = tl.bounds.w * 0.75;
    let proj_before_dup = app.document().project().clone();
    let rev_before_dup = app.document().revision();
    drag_target(
        &mut ctrl,
        &mut app,
        (&f_arr_sel, &dl_arr_sel),
        pl_entry.target,
        [bar17_dx, 0.0],
        alt_mods,
        4,
    );
    assert!(
        app.document().revision() > rev_before_dup,
        "Alt + Left-Drag on a selected placement must duplicate the multi-lane group"
    );
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(
        app.document().project(),
        &proj_before_dup,
        "Alt + Left-Drag multi-placement duplicate must commit as 1 atomic Undo entry"
    );
}

#[test]
fn discrete_switch_single_click_folded_lane_group_drag_rigid_note_clamp_ghosts_and_narrow_routing_pod(
) {
    let mut app = demo_app("discrete_switches_folded_lanes_and_ghosts");
    let mut ctrl = PointerController::new();
    let alt_mods = PointerMods {
        alt: true,
        ..PointerMods::default()
    };

    // 1. Single-clicking a discrete `ParamRef` switch (`Waveform` on VCO) steps cleanly on EVERY click
    //    (even rapid consecutive clicks within double-click window without hijacking into ValueInput!).
    let rack_id = app.document().project().voice_racks().next().unwrap().id;
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    app.pointer_lens(
        crate::focused_source(&app).sound(cadence_app::pointer::SoundOp::SelectRackModule(1)),
    )
    .unwrap();
    let (f_vco, dl_vco) = render_frame(&app);
    let iv_vco = f_vco
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Rack(iv) => Some(iv),
            _ => None,
        })
        .unwrap();
    let wave_ctrl = iv_vco
        .controls
        .iter()
        .find(|c| c.discrete && c.steppable && c.address.is_some())
        .expect("discrete steppable ParamRef switch on focused Rack module");
    let wave_addr = wave_ctrl.address.unwrap();
    let wave_idx = wave_ctrl.control_index;
    let wave_norm0 = app.parameters().read_param_normalized(wave_addr).unwrap();
    let [wx, wy] = visible_hit_point(&dl_vco, HitTarget::Rack(RackHit::ControlRow(wave_idx)));

    let t0 = Instant::now();
    ctrl.handle_event_at(
        t0,
        PointerEvent::ButtonDown {
            x: wx + 12.0,
            y: wy,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_vco,
        dl_vco.hits(),
    );
    ctrl.handle_event_at(
        t0 + Duration::from_millis(20),
        PointerEvent::ButtonUp {
            x: wx + 12.0,
            y: wy,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_vco,
        dl_vco.hits(),
    );
    let wave_norm1 = app.parameters().read_param_normalized(wave_addr).unwrap();
    assert!(
        (wave_norm1 - wave_norm0).abs() > 1e-4,
        "single Left-Click on discrete ParamRef switch must step immediately"
    );
    // Rapid second click 60ms later must keep stepping rather than opening ValueInput!
    let (f_vco2, dl_vco2) = render_frame(&app);
    ctrl.handle_event_at(
        t0 + Duration::from_millis(80),
        PointerEvent::ButtonDown {
            x: wx + 12.0,
            y: wy,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_vco2,
        dl_vco2.hits(),
    );
    ctrl.handle_event_at(
        t0 + Duration::from_millis(100),
        PointerEvent::ButtonUp {
            x: wx + 12.0,
            y: wy,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_vco2,
        dl_vco2.hits(),
    );
    assert!(
        !matches!(render_frame(&app).0.overlay, Some(OverlayView::ValueInput(_))),
        "rapid clicks on discrete steppable switch must continue stepping instead of opening ValueInput"
    );

    // 2. Active rotary knob drag locks highlight onto the dragged knob even when cursor moves 120px away.
    let cont_ctrl = iv_vco
        .controls
        .iter()
        .find(|c| !c.discrete && c.normalized.is_some() && c.address.is_some())
        .expect("continuous rotary knob on VCO");
    let cont_target = HitTarget::Rack(RackHit::ControlRow(cont_ctrl.control_index));
    let [kx, ky] = visible_hit_point(&dl_vco2, cont_target);
    ctrl.handle_event(
        PointerEvent::ButtonDown {
            x: kx,
            y: ky,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_vco2,
        dl_vco2.hits(),
    );
    ctrl.handle_event(
        PointerEvent::Move {
            x: kx + 90.0,
            y: ky - 110.0,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_vco2,
        dl_vco2.hits(),
    );
    assert!(ctrl.is_dragging());
    let (f_drag, mut dl_drag) = render_frame(&app);
    let float_before = dl_drag.base_float.quads.len();
    ctrl.draw_pointer_overlays(&mut dl_drag, &Theme::from_id(f_drag.chrome.theme));
    assert!(
        dl_drag.base_float.quads.len() > float_before,
        "active knob drag must keep highlight locked onto the dragged knob when cursor leaves cell"
    );
    ctrl.handle_event(
        PointerEvent::ButtonUp {
            x: kx + 90.0,
            y: ky - 110.0,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_drag,
        dl_drag.hits(),
    );

    // 3. `Rack → Out` renders zero horizontal parameter bars (`GAIN` / `SPREAD`) and preserves
    //    `PATCH SENDS & ROUTING` + 1-click `Bus Out` selector even in narrow (< 460px) viewports!
    let out_slot = {
        let RackLensVisualView::Voice(rv) = &iv_vco.visual else {
            unreachable!();
        };
        rv.modules
            .iter()
            .position(|m| m.kind == Some(cadence_core::rack::ModuleKindTag::Out))
            .expect("Out module pill")
    };
    app.pointer_lens(
        crate::focused_source(&app)
            .sound(cadence_app::pointer::SoundOp::SelectRackModule(out_slot)),
    )
    .unwrap();
    let (_, dl_out_wide) = render_frame(&app);
    assert!(
        !dl_out_wide.base.texts.iter().any(|t| t.text == "GAIN")
            && !dl_out_wide.base.texts.iter().any(|t| t.text == "SPREAD"),
        "Rack Out visualizer must render the 2D Stereo Soundstage without inline GAIN/SPREAD parameter bars"
    );
    let f_narrow = app.frame_view(&AudioSnapshot::default(), STATUS_LINE);
    let theme_narrow = Theme::from_id(f_narrow.chrome.theme);
    let dl_narrow = build_display_list(&f_narrow, 760.0, 900.0, 1.0, &theme_narrow);
    let iv_out = f_narrow
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Rack(iv) => Some(iv),
            _ => None,
        })
        .unwrap();
    let bus_ctrl = iv_out
        .controls
        .iter()
        .find(|c| c.module == "ROUTING" && c.label == "Output")
        .expect("Bus Out routing control on Out module");
    let bus_hit = HitTarget::Rack(RackHit::ControlRow(bus_ctrl.control_index));
    assert!(
        dl_narrow.hits().find_target(bus_hit).is_some(),
        "narrow (< 460px) focused Rack stage must fold PATCH SENDS & ROUTING + Bus Out into bottom pods without dropping hit targets"
    );
    let out_before = app.document().project().rack(rack_id).unwrap().out.output;
    let [bx, by] = visible_hit_point(&dl_narrow, bus_hit);
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: bx,
            y: by,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &f_narrow,
        dl_narrow.hits(),
    );
    assert_ne!(
        app.document().project().rack(rack_id).unwrap().out.output,
        out_before,
        "single Left-Click on Bus Out control must cycle Rack output routing target immediately"
    );
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    app.pointer_lens(
        crate::focused_source(&app).sound(cadence_app::pointer::SoundOp::SelectRackModule(1)),
    )
    .unwrap();

    // 4. `Right-Click` on a bindable Sculpt radial slider opens `BIND ·` cleanly WITHOUT leaving
    //    a mis-centered `right_ray` armed (`ctrl.is_dragging() == false`).
    let (f_rad0, dl_rad0) = render_frame(&app);
    let [rkx, rky] = visible_hit_point(&dl_rad0, cont_target);
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: rkx,
            y: rky,
            button: PointerButtonKind::Right,
            mods: PointerMods::default(),
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &f_rad0,
        dl_rad0.hits(),
    );
    let (f_rad1, dl_rad1) = render_frame(&app);
    let [p0x, p0y] = visible_hit_point(&dl_rad1, HitTarget::Radial(RadialHit::Petal(0)));
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x: p0x,
            y: p0y,
            button: PointerButtonKind::Right,
            mods: PointerMods::default(),
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &f_rad1,
        dl_rad1.hits(),
    );
    assert!(
        !ctrl.is_dragging(),
        "Right-Click on Sculpt petal must park BIND sub-ring cleanly without arming a mis-centered ray"
    );
    app.press_keys(["Esc"]).unwrap();

    // 5. Rigid `PatternMultiNote` left-wall clamping + direction reversal without offset hysteresis,
    //    plus `Alt + Left-Drag` mid-drag ghost preview quads!
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Clamp Pair".into()),
        body: NodeBody::Notes {
            length_steps: 16,
            events: vec![
                cadence_core::music::NoteEvent {
                    step: 2,
                    pitch: cadence_core::music::Pitch::Midi(64),
                    velocity: Velocity::new(0.8).unwrap(),
                    gate: NoteGate::new(0.8).unwrap(),
                    ..cadence_core::music::NoteEvent::default()
                },
                cadence_core::music::NoteEvent {
                    step: 6,
                    pitch: cadence_core::music::Pitch::Midi(67),
                    velocity: Velocity::new(0.8).unwrap(),
                    gate: NoteGate::new(0.8).unwrap(),
                    ..cadence_core::music::NoteEvent::default()
                },
            ],
        },
    })
    .unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
        .unwrap();
    app.pointer_material(
        cadence_app::pointer::MaterialOp::MarqueeSelectPatternNotes {
            start_step: 0,
            end_step: 8,
            min_midi: 60,
            max_midi: 72,
        },
    )
    .unwrap();
    let (f_pat, dl_pat) = render_frame(&app);
    let roll = dl_pat
        .hits()
        .find_target(HitTarget::Pattern(PatternHit::PianoRollBody))
        .unwrap()
        .bounds;
    let step_w = roll.w / 16.0;
    let right_note = find_first_entry(&dl_pat, |e| {
        matches!(
            e.target,
            HitTarget::Pattern(PatternHit::NoteBar {
                step: 6,
                midi: 67,
                ..
            })
        )
    });
    let [nx, ny] = [
        right_note.bounds.x + step_w * 0.4,
        right_note.bounds.y + right_note.bounds.h * 0.5,
    ];
    // Grab step 6, drag far left past step 0 (`roll.x - 2.0 * step_w` => raw step -2, raw_ds = -8),
    // clamping group `(2, 6)` at `(0, 4)`, then reverse right to cursor step 5 (`raw_ds = -1` => `(1, 5)`).
    ctrl.handle_event(
        PointerEvent::ButtonDown {
            x: nx,
            y: ny,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_pat,
        dl_pat.hits(),
    );
    ctrl.handle_event(
        PointerEvent::Move {
            x: roll.x - step_w * 2.0,
            y: ny,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_pat,
        dl_pat.hits(),
    );
    let clamped_steps: Vec<usize> = app
        .editor()
        .workspace()
        .pattern_selection()
        .selected_notes
        .iter()
        .map(|&(s, _)| s)
        .collect();
    assert_eq!(clamped_steps, vec![0, 4]);
    let (f_pat_clamped, dl_pat_clamped) = render_frame(&app);
    ctrl.handle_event(
        PointerEvent::Move {
            x: roll.x + step_w * 5.4,
            y: ny,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_pat_clamped,
        dl_pat_clamped.hits(),
    );
    let reversed_steps: Vec<usize> = app
        .editor()
        .workspace()
        .pattern_selection()
        .selected_notes
        .iter()
        .map(|&(s, _)| s)
        .collect();
    assert_eq!(
        reversed_steps,
        vec![1, 5],
        "reversing from left-wall clamp must preserve rigid grab offset under cursor step 5"
    );
    ctrl.handle_event(
        PointerEvent::ButtonUp {
            x: roll.x + step_w * 5.4,
            y: ny,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_pat_clamped,
        dl_pat_clamped.hits(),
    );

    // `Alt + Left-Drag` on selected multi-notes renders translucent ghost preview quads mid-drag!
    let (f_ghost0, dl_ghost0) = render_frame(&app);
    let moved_right_note = find_first_entry(&dl_ghost0, |e| {
        matches!(
            e.target,
            HitTarget::Pattern(PatternHit::NoteBar {
                step: 5,
                midi: 67,
                ..
            })
        )
    });
    let [gx, gy] = [
        moved_right_note.bounds.x + step_w * 0.4,
        moved_right_note.bounds.y + moved_right_note.bounds.h * 0.5,
    ];
    ctrl.handle_event(
        PointerEvent::ButtonDown {
            x: gx,
            y: gy,
            button: PointerButtonKind::Left,
            mods: alt_mods,
        },
        &mut app,
        &f_ghost0,
        dl_ghost0.hits(),
    );
    ctrl.handle_event(
        PointerEvent::Move {
            x: gx + step_w * 3.0,
            y: gy,
            mods: alt_mods,
        },
        &mut app,
        &f_ghost0,
        dl_ghost0.hits(),
    );
    let (f_ghost1, mut dl_ghost1) = render_frame(&app);
    let ghost_quads_before = dl_ghost1.base_float.quads.len();
    ctrl.draw_pointer_overlays(&mut dl_ghost1, &Theme::from_id(f_ghost1.chrome.theme));
    assert!(
        dl_ghost1.base_float.quads.len() >= ghost_quads_before + 2,
        "Alt + Left-Drag multi-note duplication must render translucent ghost quads for all selected notes mid-drag"
    );
    ctrl.cancel_active_drag(&mut app);

    // 6. Folded shared-instrument Arrange lanes (`toggle_instrument_lanes_folded`): horizontal multi-placement
    //    `Left-Drag` shifts placements in time while preserving each placement's distinct underlying `lane_id`!
    let clamp_node = app.editor().workspace().selection().node().unwrap();
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::SetBars { bars: 32 },
    })
    .unwrap();
    let shared_rack = app.document().project().lanes[0].rack;
    let lane_a = app.document().project().lanes[0].id;
    app.author(cadence_app::ScoreEdit::CreateLane {
        name: "Lead Layer B".into(),
        rack: shared_rack,
    })
    .unwrap();
    let lane_b = app.editor().workspace().selection().lane().unwrap();
    let pid_a = 9_701;
    let pid_b = 9_702;
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::PutPlacement {
            lane: lane_a,
            placement: cadence_core::material::Placement::new(pid_a, clamp_node, 256, 16),
        },
    })
    .unwrap();
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::PutPlacement {
            lane: lane_b,
            placement: cadence_core::material::Placement::new(pid_b, clamp_node, 272, 16),
        },
    })
    .unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    app.pointer_score(cadence_app::pointer::ScoreOp::SelectArrangeLane { lane_id: lane_a })
        .unwrap();
    // Fold the shared-instrument group (`toggle_fold_shared_lanes`) into row 0 (`folded_count == Some(2)`)!
    app.studio(cadence_app::StudioCommand::ToggleFoldSharedLanes)
        .unwrap();
    app.pointer_score(cadence_app::pointer::ScoreOp::MarqueeSelectArrange {
        start_row: 0,
        end_row: 0,
        start_step: 256,
        end_step: 287,
    })
    .unwrap();
    assert!(
        app.editor()
            .workspace()
            .arrange()
            .selection()
            .ids()
            .any(|id| id == pid_a)
            && app
                .editor()
                .workspace()
                .arrange()
                .selection()
                .ids()
                .any(|id| id == pid_b)
    );
    // Scroll Arrange to bar 16 (step 256) so `pid_a` is visible on the folded row, then drag +1 bar!
    app.view(ViewportOp::ScrollDeck {
        target: ViewportTarget::active(DeckKind::Arrange),
        delta_x: 16.0,
        delta_y: 0.0,
    })
    .unwrap();
    let (f_fold, dl_fold) = render_frame(&app);
    assert_eq!(find_arrange_view(&f_fold).lanes[0].folded_count, Some(2));
    let tl_fold = dl_fold
        .hits()
        .find_target(HitTarget::Arrange(ArrangeHit::TimelineBody))
        .unwrap()
        .bounds;
    let pid_a_entry = find_first_entry(&dl_fold, |e| {
        matches!(
            e.target,
            HitTarget::Arrange(ArrangeHit::Placement { placement_id, .. }) if placement_id == pid_a
        )
    });
    let one_bar_px = tl_fold.w / 16.0;
    drag_target(
        &mut ctrl,
        &mut app,
        (&f_fold, &dl_fold),
        pid_a_entry.target,
        [one_bar_px, 0.0],
        PointerMods::default(),
        4,
    );
    assert_eq!(
        app.editor()
            .workspace()
            .arrange()
            .block(app.document().project(), pid_a)
            .map(|b| b.lane),
        Some(lane_a),
        "horizontal multi-placement drag must keep pid_a on lane_a"
    );
    assert_eq!(
        app.editor()
            .workspace()
            .arrange()
            .block(app.document().project(), pid_b)
            .map(|b| b.lane),
        Some(lane_b),
        "horizontal multi-placement drag must keep pid_b on lane_b without collapsing onto lane_a"
    );
    assert!(
        app.editor()
            .workspace()
            .arrange()
            .block(app.document().project(), pid_a)
            .unwrap()
            .start_step()
            > 256
            && app
                .editor()
                .workspace()
                .arrange()
                .block(app.document().project(), pid_b)
                .unwrap()
                .start_step()
                > 272
    );
}

#[test]
fn kit_authoring_empty_pills_one_click_choices_hover_focus_patchbay_jacks_and_graph_dive() {
    let mut app = App::new_in_memory(Project::empty(), PathBuf::from("kit_studio_ux.json"))
        .expect("empty app");
    let mut ctrl = PointerController::default();

    // Empty views create directly through the same actions as populated views.
    app.studio(StudioCommand::GoDeck(DeckKind::Bank)).unwrap();
    let (f_empty_bank, dl_empty_bank) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &f_empty_bank,
        &dl_empty_bank,
        HitTarget::Bank(BankHit::EmptyCreate { material: true }),
    );
    assert!(matches!(
        app.editor().overlays().radial().map(|r| r.target),
        Some(cadence_app::RadialTarget::NewMaterial { tile: None })
    ));
    app.press_keys(["q"]).unwrap();
    assert!(app.projection(&Default::default()).authoring().is_none());
    assert_eq!(app.document().project().nodes.len(), 1);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(app.document().project().nodes.is_empty());

    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    let (f_empty_arr, dl_empty_arr) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &f_empty_arr,
        &dl_empty_arr,
        HitTarget::Arrange(ArrangeHit::AddLaneButton),
    );
    assert!(app.projection(&Default::default()).authoring().is_none());
    assert_eq!(app.document().project().lanes.len(), 1);
    assert_eq!(app.document().project().voice_rack_count(), 1);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(app.document().project().lanes.is_empty());
    assert_eq!(app.document().project().voice_rack_count(), 0);

    app.press_keys(["Ctrl+n"]).unwrap();
    let create_view = app
        .projection(&Default::default())
        .authoring()
        .expect("explicit creation menu");
    let placed_lane_idx = create_view
        .candidates
        .iter()
        .position(|c| c.label == "Placed lane")
        .expect("Placed lane row");

    // 2. 1-click activation in `NEW · choose an object` and `WorkflowForm` right-pane choices + left-pane `FieldRow` jump!
    let (f_new, dl_new) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &f_new,
        &dl_new,
        HitTarget::Overlay(OverlayHit::Row(placed_lane_idx)),
    );
    let wf_view = app
        .projection(&Default::default())
        .authoring()
        .expect("1-click Placed lane advances immediately into WorkflowForm");
    assert_eq!(wf_view.field, cadence_app::drafts::DraftField::Name);

    // Jump directly to `RackTemplate` ("Rack template") via 1-click on left-pane `OverlayHit::FieldRow`!
    let inst_kind_row = wf_view
        .fields
        .iter()
        .position(|f| f.label == cadence_app::drafts::DraftField::RackTemplate.label())
        .expect("Rack template field row");
    let (f_wf1, dl_wf1) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &f_wf1,
        &dl_wf1,
        HitTarget::Overlay(OverlayHit::FieldRow(inst_kind_row)),
    );
    let wf_kind = app.projection(&Default::default()).authoring().unwrap();
    assert_eq!(wf_kind.field, cadence_app::drafts::DraftField::RackTemplate);
    let kit_choice_idx = wf_kind
        .candidates
        .iter()
        .position(|c| c.label == "Kit / Multi-Zone")
        .expect("Kit / Multi-Zone choice");
    let (f_wf2, dl_wf2) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &f_wf2,
        &dl_wf2,
        HitTarget::Overlay(OverlayHit::Row(kit_choice_idx)),
    );
    let wf_src = app.projection(&Default::default()).authoring().unwrap();
    assert_eq!(wf_src.field, cadence_app::drafts::DraftField::KitSource);
    let blank_synth_idx = wf_src
        .candidates
        .iter()
        .position(|c| c.label == "Blank Synth Kit")
        .expect("Blank Synth Kit choice");
    let (f_wf3, dl_wf3) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &f_wf3,
        &dl_wf3,
        HitTarget::Overlay(OverlayHit::Row(blank_synth_idx)),
    );

    // Commit `PlacedLane` -> must stay in modeless `STUDIO` mode (no modal StepInsert hijack, no "Esc returns to Normal")!
    app.press_keys(["Ctrl+Enter"]).unwrap();
    assert!(app.projection(&Default::default()).authoring().is_none());
    let (f_after_commit, _) = render_frame(&app);
    assert_eq!(f_after_commit.chrome.mode_name, "STUDIO");
    assert!(!app.status().contains("Esc returns to Normal"));

    // 3. `Blank Synth Kit` seeds 4 pure-synthesis starter zones (BD 36, SD 37, CH 42 choke 1, OH 46 choke 1)
    //    with curated `panel_pins`, 0 `Sampler` modules, and 0 missing-asset warnings!
    let kit_rack = app.document().project().voice_racks().next().unwrap();
    let kit_patch = kit_rack.voice_patch().unwrap();
    assert_eq!(kit_patch.zones.len(), 4);
    assert_eq!(kit_patch.zones[0].name, "BD");
    assert_eq!(kit_patch.zones[0].low_midi, 36);
    assert_eq!(kit_patch.zones[1].name, "SD");
    assert_eq!(kit_patch.zones[2].name, "CH");
    assert_eq!(kit_patch.zones[2].choke_group, Some(1));
    assert_eq!(kit_patch.zones[3].name, "OH");
    assert_eq!(kit_patch.zones[3].choke_group, Some(1));
    assert!(!kit_patch.panel_pins.is_empty());
    assert!(
        kit_patch
            .zones
            .iter()
            .flat_map(|z| z.modules.iter())
            .all(|m| !matches!(m.kind, ModuleKind::Sampler(_))),
        "Blank Synth Kit must contain zero Sampler modules"
    );
    assert!(app.assets().resolved().issues().is_empty());
    assert!(f_after_commit.chrome.ready);
    let kit_rack_id = kit_rack.id;
    let mut expanded_rack = kit_patch.clone();

    // Pressing `3` immediately switches deck focus to `Rack` because PlacedLane commit stayed in modeless STUDIO!
    app.press_keys(["3"]).unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Rack)
    );

    // Expand the kit up to MIDI 58 (23-semitone pad span `36..=58`) and verify Pattern Piano Roll auto-frames `(35, 59)`
    // instead of defaulting to `D4` (`MIDI 62`), AND GUI `DisplayList` renders `BD` (`36`) pitch labels visibly!
    let mut top_perc = expanded_rack.zones[3].clone();
    top_perc.id = 99;
    top_perc.name = "Vibra".into();
    top_perc.low_midi = 58;
    top_perc.high_midi = 58;
    top_perc.root_midi = 58;
    top_perc.choke_group = None;
    expanded_rack.zones.push(top_perc);
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::UpdateRackVoice {
            id: kit_rack_id,
            voice: expanded_rack,
        },
    })
    .unwrap();
    app.press_keys(["2"]).unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Pattern)
    );
    let (f_pat, dl_pat) = render_frame(&app);
    let pat_view = find_pattern_view(&f_pat);
    match &pat_view.content {
        PatternContentView::Notes { pitch_range, .. } => {
            assert_eq!(
                *pitch_range,
                (35, 59),
                "23-semitone multi-zone drum kit (36..=58) must auto-frame (35, 59) instead of D4 (62)"
            );
        }
        other => panic!("expected PatternContentView::Notes, got {other:?}"),
    }
    assert!(
        dl_pat.base.texts.iter().any(|t| t.text.contains("BD")),
        "Pattern Piano Roll viewport must visibly scroll down to the drum kit's BD (MIDI 36) row even in split panes"
    );

    // 4. Cross-deck hover suppression on explicit deck focus (`1..5`, `Tab`, `G` Go Pie):
    //    With Arrange + Pattern visible simultaneously in the split layout, park the mouse cursor over Arrange,
    //    then press `2` to focus Pattern. Across `sync_hover_with_app` redraws without mouse movement,
    //    hover must stay cleared until physical `PointerEvent::Move`!
    let (f_split, dl_split) = render_frame(&app);
    assert!(
        f_split
            .decks
            .iter()
            .any(|d| matches!(d.view, DeckView::Arrange(_)))
            && f_split
                .decks
                .iter()
                .any(|d| matches!(d.view, DeckView::Pattern(_)))
    );
    let arr_lane_id = app.document().project().lanes[0].id;
    let [arr_x, arr_y] = visible_hit_point(
        &dl_split,
        HitTarget::Arrange(ArrangeHit::LaneMute {
            lane_id: arr_lane_id,
        }),
    );
    ctrl.handle_event_at(
        Instant::now(),
        PointerEvent::Move {
            x: arr_x,
            y: arr_y,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_split,
        dl_split.hits(),
    );
    assert!(app.editor().workspace().hovered_context().is_some());
    // User explicitly presses `2` to focus Pattern while leaving the physical mouse stationary over Arrange:
    app.press_keys(["2"]).unwrap();
    let (f_split2, mut dl_split2) = render_frame(&app);
    ctrl.sync_hover_with_app(&mut app, &f_split2, dl_split2.hits());
    assert!(
        app.editor().workspace().hovered_context().is_none(),
        "explicit `2` deck focus must keep stale cross-deck Arrange hover suppressed across redraws"
    );
    // `draw_pointer_overlays` must NOT paint a ghost hover highlight on the unfocused Arrange pane:
    let base_float_before = dl_split2.base_float.quads.len();
    ctrl.draw_pointer_overlays(&mut dl_split2, &Theme::cadence_dark());
    assert_eq!(
        dl_split2.base_float.quads.len(),
        base_float_before,
        "suppressed cross-deck hover must not render a stale hover highlight ring on the unfocused pane"
    );
    // Pressing `3` (`FocusInstrument`) then `V` (`begin_key_pie('v')`) or `Q` (`begin_key_pie('q')`)
    // while the stationary mouse sits over Arrange must keep focus on `Rack` and open Rack's pie!
    app.press_keys(["3"]).unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Rack)
    );
    let (f_rack_focus, dl_rack_focus) = render_frame(&app);
    ctrl.sync_hover_with_app(&mut app, &f_rack_focus, dl_rack_focus.hits());
    ctrl.begin_key_pie(
        app.bindings().workspace_pie_for_key('v').unwrap(),
        &mut app,
        &f_rack_focus,
        dl_rack_focus.hits(),
        [640.0, 400.0],
    );
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Rack),
        "`V` Lens Pie after explicit `3` deck focus must stay on Rack rather than snapping back to Arrange"
    );
    app.press_keys(["Esc"]).unwrap();
    let (f_rack_focus2, dl_rack_focus2) = render_frame(&app);
    ctrl.begin_key_pie(
        app.bindings().workspace_pie_for_key('q').unwrap(),
        &mut app,
        &f_rack_focus2,
        dl_rack_focus2.hits(),
        [640.0, 400.0],
    );
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Rack),
        "`Q` Target Pie after explicit `3` deck focus must stay on Rack rather than snapping back to Arrange"
    );
    app.press_keys(["Esc"]).unwrap();

    // Also verify `G -> 2` Go Pie latches cross-deck hover suppression:
    let (f_split2b, dl_split2b) = render_frame(&app);
    ctrl.handle_event_at(
        Instant::now(),
        PointerEvent::Move {
            x: arr_x + 2.0,
            y: arr_y + 1.0,
            mods: PointerMods::default(),
        },
        &mut app,
        &f_split2b,
        dl_split2b.hits(),
    );
    assert!(app.editor().workspace().hovered_context().is_some());
    app.press_keys(["g", "2"]).unwrap();
    let (f_split3, dl_split3) = render_frame(&app);
    ctrl.sync_hover_with_app(&mut app, &f_split3, dl_split3.hits());
    assert!(
        app.editor().workspace().hovered_context().is_none(),
        "explicit `G -> 2` Go Pie deck switch must suppress stale cross-deck hover until physical mouse move"
    );

    // 5. `Patchbay` visible port jacks on patched & unpatched modules, right-out -> left-in backward/same-col cables,
    //    patch inspector and deletion feedback.
    app.press_keys(["3"]).unwrap();
    app.press_keys(["Ctrl+w", "o"]).unwrap();
    let pb_rack = RackPatch {
        zones: vec![RackZone {
            id: 1,
            name: "PatchTest".into(),
            low_midi: 0,
            high_midi: 127,
            root_midi: 60,
            low_vel: 0.0,
            high_vel: 1.0,
            gain_db: 0.0,
            pan: 0.0,
            choke_group: None,
            muted: false,
            solo: false,
            voice: VoiceSettings::default(),
            modules: vec![
                RackModule::new(1, "Carrier VCO", ModuleKind::Vco(VcoModule::default())),
                RackModule::new(2, "Mod VCO", ModuleKind::Vco(VcoModule::default())),
                RackModule::new(3, "Pitch Env", ModuleKind::Env(EnvModule::default())),
                RackModule::new(
                    4,
                    "Unpatched Filter",
                    ModuleKind::Filter(FilterModule::default()),
                ),
                RackModule::new(5, "Out", ModuleKind::Out(OutModule::default())),
            ],
            cables: vec![
                PatchCable::new(10, 3, 1, InPort::PitchCv, 0.5),
                PatchCable::new(11, 2, 1, InPort::FmIn, 0.35),
                PatchCable::new(12, 1, 5, InPort::In, 1.0),
            ],
        }],
        ..RackPatch::default()
    };
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::UpdateRackVoice {
            id: kit_rack_id,
            voice: pb_rack,
        },
    })
    .unwrap();
    app.pointer_lens(crate::focused_source(&app).sound(
        cadence_app::pointer::SoundOp::SelectRackTab(RackTab::Patchbay),
    ))
    .unwrap();
    let (_, dl_pb) = render_frame(&app);
    // Unpatched module `4` ("Unpatched Filter") MUST still emit both output and input `PatchbayPort` hit circles!
    assert!(
        dl_pb
            .hits()
            .find_target(HitTarget::Rack(RackHit::PatchbayPort {
                module_id: 4,
                is_output: true,
                port_index: None,
            }))
            .is_some()
            && dl_pb
                .hits()
                .find_target(HitTarget::Rack(RackHit::PatchbayPort {
                    module_id: 4,
                    is_output: false,
                    port_index: Some(0),
                }))
                .is_some(),
        "unpatched Patchbay module cards must render visible input and output port jack sockets and hit circles"
    );
    // Dragging `Mod VCO` (module 2) output jack specifically onto `Carrier VCO` (module 1) `PwmCv`
    // input jack (`port_index: Some(2)`) must connect directly to `InPort::PwmCv`!
    let (f_pb_drag, dl_pb_drag) = render_frame(&app);
    let mod_out_pt = visible_hit_point(
        &dl_pb_drag,
        HitTarget::Rack(RackHit::PatchbayPort {
            module_id: 2,
            is_output: true,
            port_index: None,
        }),
    );
    let carrier_pwm_pt = visible_hit_point(
        &dl_pb_drag,
        HitTarget::Rack(RackHit::PatchbayPort {
            module_id: 1,
            is_output: false,
            port_index: Some(2),
        }),
    );
    let pwm_res = ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Drag {
            from_x: mod_out_pt[0],
            from_y: mod_out_pt[1],
            to_x: carrier_pwm_pt[0],
            to_y: carrier_pwm_pt[1],
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
            steps: 8,
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &f_pb_drag,
        dl_pb_drag.hits(),
    );
    assert!(pwm_res.outcome.changed);
    assert_eq!(
        app.document()
            .project()
            .voice_patch(kit_rack_id)
            .unwrap()
            .zones[0]
            .cables
            .last()
            .unwrap()
            .to_port,
        InPort::PwCv,
        "dropping a patch cable onto VCO's PwCv jack socket must connect directly to InPort::PwCv"
    );
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    // Every Bezier curve in Patchbay (including backward `Env col 1 -> VCO col 0` and same-column `Mod VCO -> Carrier VCO`)
    // must start strictly at the source module's right-edge output jack and end strictly at the destination's left-edge input jack!
    let m1_card = find_first_entry(&dl_pb, |e| {
        matches!(
            e.target,
            HitTarget::Rack(RackHit::PatchbayNode { module_id: 1, .. })
        )
    })
    .bounds;
    let m2_card = find_first_entry(&dl_pb, |e| {
        matches!(
            e.target,
            HitTarget::Rack(RackHit::PatchbayNode { module_id: 2, .. })
        )
    })
    .bounds;
    let m3_card = find_first_entry(&dl_pb, |e| {
        matches!(
            e.target,
            HitTarget::Rack(RackHit::PatchbayNode { module_id: 3, .. })
        )
    })
    .bounds;
    let cable_10 = dl_pb
        .hits()
        .find_target(HitTarget::Rack(RackHit::PatchbayCable { cable_id: 10 }))
        .expect("backward Env -> VCO cable hit");
    match cable_10.shape {
        cadence_gui::hit::HitShape::CubicBezier { p0, p1, p2, p3, .. } => {
            assert!(
                (p0[0] - m3_card.right()).abs() < 1.5
                    && (p3[0] - m1_card.x).abs() < 1.5
                    && p1[0] > p0[0]
                    && p2[0] < p3[0],
                "backward `Env (col 1) -> VCO (col 0)` Bezier cable must anchor right-out (`from.right()`) to left-in (`to.x`) with outward S-loop tangents; got p0={p0:?} p1={p1:?} p2={p2:?} p3={p3:?}"
            );
        }
        other => panic!("expected CubicBezier cable hit shape, got {other:?}"),
    }
    let cable_11 = dl_pb
        .hits()
        .find_target(HitTarget::Rack(RackHit::PatchbayCable { cable_id: 11 }))
        .expect("same-column Mod VCO -> Carrier VCO cable hit");
    match cable_11.shape {
        cadence_gui::hit::HitShape::CubicBezier { p0, p1, p2, p3, .. } => {
            assert!(
                (p0[0] - m2_card.right()).abs() < 1.5
                    && (p3[0] - m1_card.x).abs() < 1.5
                    && p1[0] > p0[0]
                    && p2[0] < p3[0],
                "same-column `Mod VCO -> Carrier VCO` Bezier cable must anchor right-out (`from.right()`) to left-in (`to.x`); got p0={p0:?} p1={p1:?} p2={p2:?} p3={p3:?}"
            );
        }
        other => panic!("expected CubicBezier cable hit shape, got {other:?}"),
    }
    assert!(
        dl_pb
            .base
            .texts
            .iter()
            .any(|t| t.text.contains("Drag port to patch"))
            && dl_pb.base.texts.iter().all(|t| !t.text.contains("c patch")),
        "Patchbay inspector copy must say `Drag port to patch` without stale `c patch`"
    );

    app.pointer_lens(
        crate::focused_source(&app)
            .sound(cadence_app::pointer::SoundOp::DisconnectRackCable { cable_id: 11 }),
    )
    .unwrap();
    let undo = if cfg!(target_os = "macos") {
        "Cmd+z"
    } else {
        "Ctrl+z"
    };
    assert_eq!(app.status(), format!("Cut cable c11 · {undo} undoes"));

    // 6. Unassigned `Sampler` Quick-card prompt & `Resonator` primary-source fallback on `PINS Quick`!
    let blank_sampler_rack = RackPatch::from_template(cadence_core::rack::RackTemplate::Sampler);
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::UpdateRackVoice {
            id: kit_rack_id,
            voice: blank_sampler_rack,
        },
    })
    .unwrap();
    app.pointer_lens(
        crate::focused_source(&app)
            .sound(cadence_app::pointer::SoundOp::SelectRackTab(RackTab::Panel)),
    )
    .unwrap();
    let (_, dl_smp_quick) = render_frame(&app);
    let browse = find_first_entry(&dl_smp_quick, |entry| {
        matches!(entry.target, HitTarget::Rack(RackHit::BrowseModule(_)))
    });
    let point = visible_hit_point(&dl_smp_quick, browse.target);
    assert!(
        dl_smp_quick
            .text_runs()
            .any(|run| run.text.starts_with("Browse")
                && cadence_gui::hit::HitShape::Rect(run.rect).contains(point[0], point[1])),
        "the empty Sampler card must expose a visible, clickable Browse action"
    );

    let resonator_only_rack = RackPatch {
        zones: vec![RackZone {
            id: 1,
            name: "Modal Bell".into(),
            low_midi: 0,
            high_midi: 127,
            root_midi: 60,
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
                    "Bronze Plate",
                    ModuleKind::Resonator(cadence_core::rack::ResonatorModule::default()),
                ),
                RackModule::new(2, "Out", ModuleKind::Out(OutModule::default())),
            ],
            cables: vec![PatchCable::new(1, 1, 2, InPort::In, 1.0)],
        }],
        panel_pins: Vec::new(),
        ..RackPatch::default()
    };
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::UpdateRackVoice {
            id: kit_rack_id,
            voice: resonator_only_rack,
        },
    })
    .unwrap();
    let (_, dl_res_quick) = render_frame(&app);
    assert!(
        dl_res_quick
            .hits()
            .find_target(HitTarget::Rack(RackHit::ModulePill(1)))
            .is_some()
            && dl_res_quick
                .base
                .texts
                .iter()
                .any(|t| t.text.contains("Bronze Plate")),
        "Resonator-only physical-modeling zone without pins must populate PINS Quick card via primary-source fallback"
    );

    // Also verify `ADD ZONE -> 8 (Blank Synth Kit)` on a rack with a full-keyboard `0..=127` zone
    // appends BD (36), SD (37), CH (42), OH (46) on their canonical drum pad keys without stacking onto MIDI 127:
    app.pointer_lens(
        crate::focused_source(&app)
            .sound(cadence_app::pointer::SoundOp::SelectRackTab(RackTab::Zones)),
    )
    .unwrap();
    app.press_keys(["c", "8"]).unwrap();
    let zones_after = &app
        .document()
        .project()
        .voice_patch(kit_rack_id)
        .unwrap()
        .zones;
    assert_eq!(zones_after.len(), 5);
    assert_eq!(zones_after[1].name, "BD");
    assert_eq!(zones_after[1].low_midi, 36);
    assert_eq!(zones_after[2].name, "SD");
    assert_eq!(zones_after[2].low_midi, 37);
    assert_eq!(zones_after[3].name, "CH");
    assert_eq!(zones_after[3].low_midi, 42);
    assert_eq!(zones_after[4].name, "OH");
    assert_eq!(zones_after[4].low_midi, 46);
    assert_eq!(zones_after[3].choke_group, zones_after[4].choke_group);
    assert!(zones_after[3].choke_group.is_some());

    // Double-clicking a Drum Kit placement in `Arrange` after scrolling `pattern_pitch_scroll` on
    // another node must reset `pattern_pitch_scroll` to `0` and frame the kit pads cleanly:
    let mut pitch_app =
        App::new_in_memory(Project::empty(), PathBuf::from("arrange_kit_framing.json")).unwrap();
    pitch_app
        .author(cadence_app::MaterialEdit::CreateNode {
            name: Some("LeadNotes".into()),
            body: cadence_core::material::NodeBody::Notes {
                length_steps: 16,
                events: Vec::new(),
            },
        })
        .unwrap();
    let lead_node = pitch_app.document().project().nodes[0].id;
    pitch_app
        .author(cadence_app::MaterialEdit::CreateNode {
            name: Some("KitNotes".into()),
            body: cadence_core::material::NodeBody::Notes {
                length_steps: 16,
                events: Vec::new(),
            },
        })
        .unwrap();
    let kit_node = pitch_app.document().project().nodes[1].id;
    pitch_app
        .author(cadence_app::RackOp::CreateRack {
            name: "LeadSynth".into(),
            role: RackRole::Voice,
            sound: Some(cadence_app::workflow::SoundChoice::Template(
                cadence_core::rack::RackTemplate::Synth,
            )),
        })
        .unwrap();
    let lead_rack = pitch_app.document().project().racks[0].id;
    pitch_app
        .author(cadence_app::RackOp::CreateRack {
            name: "DrumSynth".into(),
            role: RackRole::Voice,
            sound: Some(cadence_app::workflow::SoundChoice::Template(
                cadence_core::rack::RackTemplate::SynthKit,
            )),
        })
        .unwrap();
    let kit_rack = pitch_app.document().project().racks[1].id;
    pitch_app
        .author(cadence_app::ScoreEdit::CreateLane {
            name: "Lead".into(),
            rack: lead_rack,
        })
        .unwrap();
    let melodic_lane_id = pitch_app.document().project().lanes[0].id;
    pitch_app
        .author(cadence_app::ScoreEdit::CreateLane {
            name: "Drums".into(),
            rack: kit_rack,
        })
        .unwrap();
    let drum_lane_id = pitch_app.document().project().lanes[1].id;
    pitch_app
        .author(cadence_app::ScoreEdit::PlaceNode {
            lane: melodic_lane_id,
            node: lead_node,
            start_step: 0,
            length_steps: 16,
            phase: cadence_core::material::PhaseMode::default(),
            offset_steps: 0,
            context: cadence_core::material::ContextMode::default(),
            voice: cadence_core::material::VoiceSlots::default(),
        })
        .unwrap();
    let melodic_pl_id = pitch_app.document().project().lanes[0].placements[0].id;
    pitch_app
        .author(cadence_app::ScoreEdit::PlaceNode {
            lane: drum_lane_id,
            node: kit_node,
            start_step: 0,
            length_steps: 16,
            phase: cadence_core::material::PhaseMode::default(),
            offset_steps: 0,
            context: cadence_core::material::ContextMode::default(),
            voice: cadence_core::material::VoiceSlots::default(),
        })
        .unwrap();
    let drum_pl_id = pitch_app.document().project().lanes[1].placements[0].id;
    pitch_app
        .pointer_score(cadence_app::pointer::ScoreOp::OpenArrangePlacement {
            lane_id: melodic_lane_id,
            placement_id: melodic_pl_id,
            start_step: 0,
        })
        .unwrap();
    pitch_app
        .view(ViewportOp::ScrollDeck {
            target: ViewportTarget::active(DeckKind::Pattern),
            delta_x: 0.0,
            delta_y: 15.0,
        })
        .unwrap();
    assert_eq!(
        pitch_app
            .frame_view(&cadence_core::runtime::AudioSnapshot::default(), "")
            .deck_zoom
            .pattern_pitch_scroll,
        15
    );
    pitch_app
        .pointer_score(cadence_app::pointer::ScoreOp::OpenArrangePlacement {
            lane_id: drum_lane_id,
            placement_id: drum_pl_id,
            start_step: 0,
        })
        .unwrap();
    assert_eq!(
        pitch_app
            .frame_view(&cadence_core::runtime::AudioSnapshot::default(), "")
            .deck_zoom
            .pattern_pitch_scroll,
        0,
        "opening a Drum Kit placement from Arrange must reset stale pattern_pitch_scroll to 0"
    );

    // 7. `Signal Graph` & `Composition Graph` double-click dive into `Pattern` and `Rack`!
    let mut g_app = demo_app("graph_dive_ux");
    g_app
        .studio(StudioCommand::GoDeck(DeckKind::Graph))
        .unwrap();
    let (f_sig, dl_sig) = render_frame(&g_app);
    double_click_target(
        &mut ctrl,
        &mut g_app,
        &f_sig,
        &dl_sig,
        HitTarget::Graph(GraphHit::SignalNode { col: 1, row: 0 }),
    );
    assert_eq!(
        g_app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Pattern),
        "double-clicking a Pattern node in Signal Graph must dive into Pattern"
    );

    g_app
        .studio(StudioCommand::GoDeck(DeckKind::Graph))
        .unwrap();
    let (f_sig2, dl_sig2) = render_frame(&g_app);
    double_click_target(
        &mut ctrl,
        &mut g_app,
        &f_sig2,
        &dl_sig2,
        HitTarget::Graph(GraphHit::SignalNode { col: 2, row: 0 }),
    );
    assert_eq!(
        g_app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Rack),
        "double-clicking a Lane node in Signal Graph must open its Sound Rack"
    );

    g_app
        .studio(StudioCommand::GoDeck(DeckKind::Graph))
        .unwrap();
    let (f_sig3, dl_sig3) = render_frame(&g_app);
    double_click_target(
        &mut ctrl,
        &mut g_app,
        &f_sig3,
        &dl_sig3,
        HitTarget::Graph(GraphHit::SignalNode { col: 3, row: 0 }),
    );
    assert_eq!(
        g_app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Rack),
        "double-clicking a Voice Rack node in Signal Graph must dive into Rack"
    );

    g_app
        .studio(StudioCommand::GoDeck(DeckKind::Graph))
        .unwrap();
    g_app
        .studio(StudioCommand::SetGraphMode(GraphMode::Composition))
        .unwrap();
    let (f_comp, dl_comp) = render_frame(&g_app);
    double_click_target(
        &mut ctrl,
        &mut g_app,
        &f_comp,
        &dl_comp,
        HitTarget::Graph(GraphHit::CompNode { col: 0, row: 0 }),
    );
    assert_eq!(
        g_app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Pattern),
        "double-clicking a Node card in Composition Graph must dive into Pattern"
    );
}

#[test]
fn hover_solo_and_mute_target_lanes_on_placements_and_conductor_orbit_and_authoring_pills_commit_or_cancel(
) {
    let sg_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/shared-ground/project.json");
    let sg_bytes =
        cadence_core::store::read_bounded(&sg_path, cadence_core::store::MAX_PROJECT_BYTES)
            .expect("read Shared Ground");
    let (project, _) =
        cadence_formats::project::parse_document_json(&sg_bytes).expect("parse Shared Ground");
    let lane_id = |name: &str| {
        project
            .lanes
            .iter()
            .find(|l| l.name == name)
            .unwrap_or_else(|| panic!("Shared Ground lane '{name}' missing"))
            .id
    };
    let kick_lane = lane_id("Kick");
    let clap_lane = lane_id("Clap");
    let bass_lane = lane_id("Bass");
    let verse_sec = project
        .sections
        .iter()
        .find(|s| s.name == "Verse")
        .expect("Verse section");
    let chorus_sec = project
        .sections
        .iter()
        .find(|s| s.name == "Chorus")
        .expect("Chorus section");
    let section_play = |sec: &cadence_core::material::Section, target_lane: u64| {
        sec.items
            .iter()
            .find_map(|it| match it {
                cadence_core::material::Item::Play { lane, placement } if *lane == target_lane => {
                    Some(placement.id)
                }
                _ => None,
            })
            .expect("section placement for lane")
    };
    let verse_kick_pl = section_play(verse_sec, kick_lane);
    let verse_bass_pl = section_play(verse_sec, bass_lane);
    let chorus_bass_pl = section_play(chorus_sec, bass_lane);
    let verse_inst1 = project
        .instances
        .iter()
        .find(|i| i.section == verse_sec.id && i.start_step == 0)
        .expect("Verse instance #1")
        .id;
    let chorus_inst2 = project
        .instances
        .iter()
        .find(|i| i.section == chorus_sec.id && i.start_step == 384)
        .expect("Chorus instance #2")
        .id;

    let mut app = App::new_in_memory(project, PathBuf::from("sg_hover_solo.json")).unwrap();
    let mut ctrl = PointerController::new();

    // 1. Open `Section ~Verse` in standalone `Orbit` Lens: hovering `Bass` PartPill
    //    and pressing `S` / `W` toggles `SetLaneSolo` / `SetLaneMuted` on `Bass`
    //    instead of Mixer Rack solo/mute!
    app.pointer_score(cadence_app::pointer::ScoreOp::OpenArrangeSection {
        instance_id: verse_inst1,
    })
    .unwrap();
    let (f_sec, dl_sec) = render_frame(&app);
    let [bx, by] = visible_hit_point(
        &dl_sec,
        HitTarget::Orbit(OrbitHit::PartPill {
            lane_id: bass_lane,
            placement_id: verse_bass_pl,
            start_step: 0,
        }),
    );
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Move {
            x: bx,
            y: by,
            mods: PointerMods::default(),
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &f_sec,
        dl_sec.hits(),
    );
    app.press_keys(["s"]).unwrap();
    assert!(
        app.document().flags().lane_solo(bass_lane),
        "S over Orbit PartPill must solo Bass lane"
    );
    assert!(
        app.document().flags().solo_racks.is_empty(),
        "S over Orbit PartPill must not leak to Mixer Rack solo"
    );
    app.press_keys(["s"]).unwrap();
    assert!(!app.document().flags().lane_solo(bass_lane));

    app.press_keys(["w"]).unwrap();
    assert!(
        app.document().flags().lane_muted(bass_lane),
        "W over Orbit PartPill must mute Bass lane"
    );
    app.press_keys(["w"]).unwrap();
    assert!(!app.document().flags().lane_muted(bass_lane));

    // 2. With pointer leaving the window (`hovered == None`) inside `Orbit` Lens, `S` and `W`
    //    target `selected_lane` (`Bass`) via `NormalScope::Orbit` instead of Mixer Rack solo/mute!
    ctrl.handle_event(PointerEvent::Leave, &mut app, &f_sec, dl_sec.hits());
    app.press_keys(["s"]).unwrap();
    assert!(
        app.document().flags().lane_solo(bass_lane),
        "Orbit unhovered S must solo selected_lane"
    );
    assert!(app.document().flags().solo_racks.is_empty());
    app.press_keys(["s"]).unwrap();
    assert!(!app.document().flags().lane_solo(bass_lane));

    app.press_keys(["w"]).unwrap();
    assert!(
        app.document().flags().lane_muted(bass_lane),
        "Orbit unhovered W must mute selected_lane"
    );
    app.press_keys(["w"]).unwrap();
    assert!(!app.document().flags().lane_muted(bass_lane));

    // 3. Select Bass placement ring in Orbit: hovering sibling `Kick` PhaseHandle
    //    and pressing `S` / `W` toggles `Kick` lane solo/mute!
    app.pointer_score(cadence_app::pointer::ScoreOp::SelectOrbitPlacement {
        lane_id: bass_lane,
        placement_id: verse_bass_pl,
        start_step: 0,
        open: false,
    })
    .unwrap();
    let (f_pl, dl_pl) = render_frame(&app);
    let kick_handle = find_first_entry(&dl_pl, |e| {
        matches!(
            e.target,
            HitTarget::Orbit(OrbitHit::PhaseHandle { placement_id, .. })
                if placement_id == verse_kick_pl
        )
    });
    let [kx, ky] = visible_hit_point(&dl_pl, kick_handle.target);
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Move {
            x: kx,
            y: ky,
            mods: PointerMods::default(),
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &f_pl,
        dl_pl.hits(),
    );
    app.press_keys(["s"]).unwrap();
    assert!(
        app.document().flags().lane_solo(kick_lane) && !app.document().flags().lane_solo(bass_lane),
        "S over sibling OrbitPhaseHandle must solo that ring's lane (Kick)"
    );
    app.press_keys(["s", "w"]).unwrap();
    assert!(
        !app.document().flags().lane_solo(kick_lane)
            && app.document().flags().lane_muted(kick_lane)
    );
    app.press_keys(["w"]).unwrap();
    assert!(!app.document().flags().lane_muted(kick_lane));

    // 4. While `Pattern` is the active pane (and even with an Arrange multi-selection active),
    //    hovering an `ArrangeHit::Placement` (`Clap`) and pressing `S` / `W`
    //    toggles `SetLaneSolo` / `SetLaneMuted` on `Clap` directly!
    app.pointer_score(cadence_app::pointer::ScoreOp::MarqueeSelectArrange {
        start_row: 0,
        end_row: 1,
        start_step: 0,
        end_step: 63,
    })
    .unwrap();
    app.press_keys(["2"]).unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Pattern)
    );
    let (f_pat, dl_pat) = render_frame(&app);
    let clap_pl = find_first_entry(&dl_pat, |e| {
        matches!(
            e.target,
            HitTarget::Arrange(ArrangeHit::Placement { lane_id, .. }) if lane_id == clap_lane
        )
    });
    let [cx, cy] = visible_hit_point(&dl_pat, clap_pl.target);
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Move {
            x: cx,
            y: cy,
            mods: PointerMods::default(),
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &f_pat,
        dl_pat.hits(),
    );
    app.press_keys(["s"]).unwrap();
    assert!(
        app.document().flags().lane_solo(clap_lane),
        "S over Arrange placement must solo hovered Clap lane even when Pattern was active and Arrange had a multi-selection"
    );
    assert!(app.document().flags().solo_racks.is_empty());
    app.press_keys(["s", "w"]).unwrap();
    assert!(
        !app.document().flags().lane_solo(clap_lane)
            && app.document().flags().lane_muted(clap_lane)
    );
    app.press_keys(["w"]).unwrap();
    assert!(!app.document().flags().lane_muted(clap_lane));

    // 4b. Repeated section instance (`Chorus` pass #2 at `start_step = 384`, bar 25) in
    //     "Only This Pane" layout (`z -> s`, `Arrange` absent from `frame.decks`): hovering `Bass`
    //     OrbitPartPill and pressing `S` solos `Bass` AND syncs `arrange_ui.step` to `384` (never
    //     `0` or `128`), and clicking `OrbitPartPill` opens `PLACEMENT Bass Line · Bass · B25`!
    app.press_keys(["Esc"]).unwrap(); // clear Arrange multi-selection
    app.pointer_score(cadence_app::pointer::ScoreOp::OpenArrangeSection {
        instance_id: chorus_inst2,
    })
    .unwrap();
    app.press_keys(["z", "s"]).unwrap();
    let (f_rep, dl_rep) = render_frame(&app);
    assert!(
        f_rep.decks.iter().all(|d| d.kind != DeckKind::Arrange),
        "Only This Pane on Section deck must omit Arrange from frame.decks"
    );
    let rep_pill = HitTarget::Orbit(OrbitHit::PartPill {
        lane_id: bass_lane,
        placement_id: chorus_bass_pl,
        start_step: 384,
    });
    let [rx, ry] = visible_hit_point(&dl_rep, rep_pill);
    ctrl.apply_synthetic_gesture(
        SyntheticPointerGesture::Move {
            x: rx,
            y: ry,
            mods: PointerMods::default(),
        },
        &mut app,
        &cadence_core::runtime::AudioSnapshot::default(),
        &f_rep,
        dl_rep.hits(),
    );
    app.press_keys(["s"]).unwrap();
    assert!(app.document().flags().lane_solo(bass_lane));
    assert_eq!(
        app.editor().workspace().arrange().step,
        384,
        "hovering Orbit PartPill on Chorus repeat #2 with Arrange hidden must sync arrange_ui.step to 384"
    );
    app.press_keys(["s"]).unwrap();
    assert!(!app.document().flags().lane_solo(bass_lane));

    click_target(&mut ctrl, &mut app, &f_rep, &dl_rep, rep_pill);
    let (f_rep_pl, _) = render_frame(&app);
    let orbit_view = f_rep_pl
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Orbit(o) => Some(o),
            _ => None,
        })
        .expect("OrbitDeckView after clicking Orbit PartPill");
    assert!(
        orbit_view
            .rings
            .iter()
            .any(|r| r.placement_id == chorus_bass_pl && r.start_step == 384 && r.is_hero),
        "clicking Orbit PartPill on Chorus repeat #2 must focus B25 placement ring as hero"
    );

    // 5. `DraftView` sheet footer `[Cancel]` (`ActionButton(1)`) and `[Commit]` (`ActionButton(0)`)
    //    pills dismiss and commit `Create`, `Workflow`, and `Authoring` drafts in 1 click!
    app.press_keys(["Ctrl+n"]).unwrap();
    let (f_cancel_cr, dl_cancel_cr) = render_frame(&app);
    assert!(
        matches!(f_cancel_cr.overlay, Some(OverlayView::Authoring(_))),
        "Ctrl+n must open Create chooser Authoring overlay"
    );
    click_target(
        &mut ctrl,
        &mut app,
        &f_cancel_cr,
        &dl_cancel_cr,
        HitTarget::Overlay(OverlayHit::ActionButton(1)),
    );
    let (f_after_cr, _) = render_frame(&app);
    assert!(
        f_after_cr.overlay.is_none(),
        "clicking [Cancel] pill on Create chooser must dismiss cleanly"
    );
    let lanes_before = app.document().project().lanes.len();
    app.press_keys(["Ctrl+n", "p"]).unwrap();
    assert!(app.bindings().authoring());
    let (f_cancel_wf, dl_cancel_wf) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &f_cancel_wf,
        &dl_cancel_wf,
        HitTarget::Overlay(OverlayHit::ActionButton(1)),
    );
    assert!(
        !app.bindings().authoring() && app.document().project().lanes.len() == lanes_before,
        "clicking [Cancel] pill must dismiss active workflow draft cleanly"
    );

    app.press_keys(["Ctrl+n", "p"]).unwrap();
    app.press_keys([cadence_app::KeyStep::text("SynthHook")])
        .unwrap();
    let (f_commit_wf, dl_commit_wf) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &f_commit_wf,
        &dl_commit_wf,
        HitTarget::Overlay(OverlayHit::ActionButton(0)),
    );
    assert!(
        !app.bindings().authoring() && app.document().project().lanes.len() == lanes_before + 1,
        "clicking [Commit] pill must commit active workflow draft in 1 click"
    );
    assert_eq!(
        app.document().project().lanes.last().unwrap().name,
        "SynthHook"
    );

    let nodes_before = app.document().project().nodes.len();
    app.press_keys(["Ctrl+n", "n"]).unwrap();
    app.press_keys([cadence_app::KeyStep::text("OrbitCell")])
        .unwrap();
    let (f_commit_node, dl_commit_node) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &f_commit_node,
        &dl_commit_node,
        HitTarget::Overlay(OverlayHit::ActionButton(0)),
    );
    assert!(
        !app.bindings().authoring() && app.document().project().nodes.len() == nodes_before + 1,
        "clicking [Commit] pill must also commit active pattern authoring draft in 1 click"
    );
}

#[test]
fn rack_module_bypass_and_kit_zone_mute_solo_dispatch_via_hover_and_clicks() {
    let mut app = App::new_in_memory(Project::empty(), "rack_byp_ms.json".into()).unwrap();
    app.author(cadence_app::RackOp::CreateRack {
        name: "Kit".into(),
        role: RackRole::Voice,
        sound: Some(cadence_app::workflow::SoundChoice::Template(
            cadence_core::rack::RackTemplate::SynthKit,
        )),
    })
    .unwrap();
    let rack_id = app.document().project().racks[0].id;
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    app.studio(StudioCommand::SetRackTab(RackTab::Panel))
        .unwrap();
    app.pointer_lens(
        crate::focused_source(&app).sound(cadence_app::pointer::SoundOp::ToggleRackKitGrid),
    )
    .unwrap();

    let mut ctrl = PointerController::new();
    let (frame, dl) = render_frame(&app);

    // 1. Direct click on ZoneMute(0) and ZoneSolo(1) on Kit Zone cards.
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Rack(RackHit::ZoneMute(0)),
    );
    let patch = app.document().project().voice_patch(rack_id).unwrap();
    assert!(patch.zones[0].muted);
    assert!(!patch.zone_audible(&patch.zones[0]));

    let (frame2, dl2) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame2,
        &dl2,
        HitTarget::Rack(RackHit::ZoneSolo(1)),
    );
    let patch = app.document().project().voice_patch(rack_id).unwrap();
    assert!(patch.zones[1].solo);
    assert!(patch.zone_audible(&patch.zones[1]));
    assert!(!patch.zone_audible(&patch.zones[2]));

    // 2. Hover-first `w` and `s` on KitZoneCard(0) toggle zone mute and solo directly.
    let (frame3, dl3) = render_frame(&app);
    let [cx, cy] = visible_hit_point(&dl3, HitTarget::Rack(RackHit::KitZoneCard(0)));
    ctrl.handle_event(
        PointerEvent::Move {
            x: cx,
            y: cy,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame3,
        dl3.hits(),
    );
    app.press_keys(["w"]).unwrap();
    assert!(
        !app.document().project().voice_patch(rack_id).unwrap().zones[0].muted,
        "hover-first w on KitZoneCard(0) must unmute zone 0"
    );
    app.press_keys(["s"]).unwrap();
    assert!(
        app.document().project().voice_patch(rack_id).unwrap().zones[0].solo,
        "hover-first s on KitZoneCard(0) must solo zone 0"
    );

    // 3. Open zone 0 circuit, hover a bypassable module pill, press `w` -> bypassed, then click `BYP` pill -> active.
    app.pointer_lens(
        crate::focused_source(&app).sound(cadence_app::pointer::SoundOp::SelectRackKitZone(0)),
    )
    .unwrap();
    let (frame4, dl4) = render_frame(&app);
    let mod_entry = find_first_entry(
        &dl4,
        |e| matches!(e.target, HitTarget::Rack(RackHit::ModulePill(slot)) if slot >= 1),
    );
    let HitTarget::Rack(RackHit::ModulePill(pill_slot)) = mod_entry.target else {
        unreachable!();
    };
    let target_mid = frame4
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Rack(inst) => match &inst.visual {
                RackLensVisualView::Voice(r) => r.modules.get(pill_slot).and_then(|m| m.module_id),
                _ => None,
            },
            _ => None,
        })
        .expect("resolved module_id for hovered pill");
    let [mx, my] = visible_hit_point(&dl4, mod_entry.target);
    ctrl.handle_event(
        PointerEvent::Move {
            x: mx,
            y: my,
            mods: PointerMods::default(),
        },
        &mut app,
        &frame4,
        dl4.hits(),
    );
    app.press_keys(["w"]).unwrap();
    assert!(
        app.document().project().voice_patch(rack_id).unwrap().zones[0]
            .module(target_mid)
            .is_some_and(|m| m.bypassed),
        "hover-first w on Rack module pill must bypass that module"
    );

    // Clicking the rendered BYP badge on the Quick card re-enables the module.
    let (frame5, dl5) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame5,
        &dl5,
        HitTarget::Rack(RackHit::ModuleBypass(target_mid)),
    );
    assert!(
        !app.document().project().voice_patch(rack_id).unwrap().zones[0]
            .module(target_mid)
            .is_some_and(|m| m.bypassed),
        "clicking BYP badge on bypassed Quick module card must re-enable it"
    );
}

#[test]
fn bus_and_master_sound_rack_chain_and_add_effect_radial_dispatch() {
    use cadence_app::{Detail, RadialTarget};

    let mut app = demo_app("bus_master_sound_rack_dispatch");
    let bus_id = app
        .document()
        .project()
        .racks
        .iter()
        .find(|r| r.role() == RackRole::Bus)
        .expect("demo Bus rack")
        .id;
    let bus_ref = RackRef::Rack(bus_id);

    use cadence_core::mixer::EffectKindTag::{Eq, Limiter};
    for (target_rack, kind) in [(bus_ref, Eq), (RackRef::Master, Limiter)] {
        // Seed one FX device on the Bus/Master chain before opening the Mixer strip.
        app.author(cadence_app::RackOp::AddEffect {
            rack: target_rack,
            kind,
        })
        .unwrap();
        let added_fx_id = app
            .document()
            .project()
            .rack_ref(target_rack)
            .expect("rack exists")
            .chain
            .last()
            .expect("added effect")
            .id;

        // (a) Double-clicking the Bus/Master Mixer strip opens its unified Sound Rack.
        app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let (f_mix, dl_mix) = render_frame(&app);
        let mut ctrl = PointerController::new();
        double_click_target(
            &mut ctrl,
            &mut app,
            &f_mix,
            &dl_mix,
            HitTarget::Mixer(MixerHit::Strip(target_rack)),
        );
        assert_eq!(app.editor().workspace().detail(), Detail::Rack(target_rack));
        assert_eq!(
            app.editor().workspace().focused_deck_kind(),
            Some(DeckKind::Rack)
        );

        let (f_rack, dl_rack) = render_frame(&app);
        let rack_lens = f_rack
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Rack(rv) => Some(rv),
                _ => None,
            })
            .expect("Bus/Master RackLensView");
        assert_eq!(rack_lens.rack_ref, target_rack);
        assert!(matches!(rack_lens.visual, RackLensVisualView::Bus(_)));

        // (b) Clicking `RackHit::AddChainEffect` opens the `AddRackEffect` radial.
        ctrl = PointerController::new();
        click_target(
            &mut ctrl,
            &mut app,
            &f_rack,
            &dl_rack,
            HitTarget::Rack(RackHit::AddChainEffect),
        );
        assert_eq!(
            app.editor().overlays().radial().map(|r| r.target),
            Some(RadialTarget::AddRackEffect { rack: target_rack }),
            "RackHit::AddChainEffect must open AddRackEffect radial for {target_rack:?}"
        );
        app.studio(cadence_app::StudioCommand::DismissOverlay)
            .unwrap();

        // (c) Clicking `RackHit::ChainEffect(id)` edits that Effect IN-PLACE inside the Sound Rack.
        let (f_fx, dl_fx) = render_frame(&app);
        ctrl = PointerController::new();
        click_target(
            &mut ctrl,
            &mut app,
            &f_fx,
            &dl_fx,
            HitTarget::Rack(RackHit::ChainEffect(added_fx_id)),
        );
        assert_eq!(app.editor().workspace().detail(), Detail::Rack(target_rack));
        assert_eq!(
            app.editor().workspace().focused_deck_kind(),
            Some(DeckKind::Rack)
        );
        assert_eq!(
            app.editor().workspace().rack_chain_focus(target_rack),
            cadence_app::RackChainFocus::Effect(added_fx_id),
            "RackHit::ChainEffect must edit Effect in-place inside Sound Rack"
        );

        // (d) Clicking `RackHit::AddModulator` opens `AddRackModulator`, and `RackHit::ChainOut` focuses Out.
        let (f_mod, dl_mod) = render_frame(&app);
        ctrl = PointerController::new();
        click_target(
            &mut ctrl,
            &mut app,
            &f_mod,
            &dl_mod,
            HitTarget::Rack(RackHit::AddModulator),
        );
        assert_eq!(
            app.editor().overlays().radial().map(|r| r.target),
            Some(RadialTarget::AddRackModulator { rack: target_rack }),
            "RackHit::AddModulator must open AddRackModulator radial for {target_rack:?}"
        );
        app.studio(cadence_app::StudioCommand::DismissOverlay)
            .unwrap();

        let (f_out, dl_out) = render_frame(&app);
        ctrl = PointerController::new();
        click_target(
            &mut ctrl,
            &mut app,
            &f_out,
            &dl_out,
            HitTarget::Rack(RackHit::ChainOut),
        );
        assert_eq!(
            app.editor().workspace().rack_chain_focus(target_rack),
            cadence_app::RackChainFocus::Out
        );
    }
}

pub(crate) fn focused_source(app: &cadence_app::App) -> cadence_app::pointer::LensSource {
    app.frame_view(&Default::default(), "test")
        .focused_lens_source()
        .expect("a projected graph, voice or sampler")
}
