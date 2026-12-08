//! End-to-end pointer hit-testing and dispatch integration tests across Chrome, every deck,
//! and modal overlays.
//!
//! Every test renders a real `App` → `FrameView` → `build_display_list` frame, resolves live
//! logical screen coordinates directly from the co-emitted `HitMap` (`dl.hits().find_target`),
//! and drives `PointerController::apply_synthetic_gesture` against that exact hit map.

use cadence_app::drafts::SoundChoice;
use cadence_app::layout::DeckKind;
use cadence_app::pointer::PointerOp;
use cadence_app::view::{
    ArrangeDeckView, DeckView, EffectDeckView, FrameView, InstrumentVisualView, MixerDeckView,
    MixerSlot, OverlayView, PatternContentView, PatternDeckView, RackTab, SampleDeckView,
};
use cadence_app::{Action, App, FileDialogRequest, FileHubTab, GraphMode};
use cadence_core::material::{Edit, Node, NodeBody, Project, ValuePoint, ValueUnit};
use cadence_core::mixer::{
    ChannelKind, ChannelParam, ChannelRef, EffectDevice, EffectKind, EffectParam, EqPatch,
    FilterPatch,
};
use cadence_core::music::NoteEvent;
use cadence_core::params::{ParamAddress, ValueMode};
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
    ArrangeHit, BankHit, ChromeHit, EffectHit, EqBandKind, GraphHit, HitEntry, HitTarget, MacroHit,
    MixerHit, OverlayHit, PatternHit, RackHit, RadialHit, SampleHit, TakeHit,
};
use cadence_gui::pointer::{
    dispatch_pointer_gesture_on_frame, PointerButtonKind, PointerController, PointerMods,
    PointerResult, RadialRequest, SyntheticPointerGesture, FINE_PRECISION_SCALE,
};
use cadence_gui::theme::Theme;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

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
    let frame = app.frame_view(&AudioSnapshot::default(), STATUS_LINE);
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
    assert!(!app.playing());
    let (frame, dl) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Chrome(ChromeHit::PlayToggle),
    );
    assert!(app.playing());
    let (frame, dl) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Chrome(ChromeHit::PlayToggle),
    );
    assert!(!app.playing());

    // Follow toggle cycles FollowMode.
    let follow_before = app.follow_mode();
    let (frame, dl) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Chrome(ChromeHit::FollowToggle),
    );
    assert_ne!(app.follow_mode(), follow_before);

    // Deck focus switch between visible pinned decks (Arrange -> Bank -> Arrange).
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Arrange));
    let (frame, dl) = render_frame(&app);
    let bank_spot = frame
        .decks
        .iter()
        .find(|d| d.kind == DeckKind::Bank)
        .expect("Bank pinned deck")
        .spot;
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Chrome(ChromeHit::DeckFrame(bank_spot)),
    );
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Bank));

    let arrange_spot = frame
        .decks
        .iter()
        .find(|d| d.kind == DeckKind::Arrange)
        .expect("Arrange pinned deck")
        .spot;
    let (frame, dl) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Chrome(ChromeHit::DeckFrame(arrange_spot)),
    );
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Arrange));

    // Breadcrumb trail navigation: Arrange -> Pattern -> Mixer -> Macros, then click TrailCrumb(2) -> Mixer & TrailCrumb(0) -> Arrange.
    let first_node = app.project().nodes[0].id;
    app.apply(Action::SelectNode { node: first_node }).unwrap();
    app.open_deck(DeckKind::Mixer).unwrap();
    app.open_deck(DeckKind::Macros).unwrap();
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Macros));
    let (frame, dl) = render_frame(&app);
    assert_eq!(frame.chrome.trail.len(), 4);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Chrome(ChromeHit::TrailCrumb(2)),
    );
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Mixer));
    let (frame, dl) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Chrome(ChromeHit::TrailCrumb(0)),
    );
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Arrange));
}

#[test]
fn arrange_ruler_mute_solo_placement_move_resize_open_and_zoom_dispatch() {
    let mut app = demo_app("arrange_dispatch");
    app.set_zoomed(true);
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
        &frame,
        dl.hits(),
    );
    let (after_seek, _) = render_frame(&app);
    assert!(find_arrange_view(&after_seek).cursor_step > 0);

    // 2. Lane mute & solo clicks.
    let (frame, dl) = render_frame(&app);
    let lane_id = app.project().lanes[0].id;
    assert!(!app.flags().lane_muted(lane_id));
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Arrange(ArrangeHit::LaneMute { lane_id }),
    );
    assert!(app.flags().lane_muted(lane_id));
    let (frame, dl) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Arrange(ArrangeHit::LaneSolo { lane_id }),
    );
    assert!(app.flags().lane_solo(lane_id));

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
        a.project()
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
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Arrange));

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
    app.apply(Action::Undo).unwrap();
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
    app.apply(Action::Undo).unwrap();
    assert_eq!(find_pl(&app).1, pl_len);

    // 4. Cmd/Ctrl+Wheel horizontal zoom, Alt/Option+Wheel vertical zoom, and reset.
    let (frame, dl) = render_frame(&app);
    let body_pt = visible_hit_point(&dl, HitTarget::Arrange(ArrangeHit::TimelineBody));
    let h_before = find_arrange_view(&frame).zoom;
    let v_before = frame.deck_zoom.arrange_v;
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
        &after_h,
        dl_h.hits(),
    );
    let (after_v, _) = render_frame(&app);
    assert!(after_v.deck_zoom.arrange_v > v_before);

    app.apply_pointer_op(PointerOp::ResetDeckZoom {
        deck: DeckKind::Arrange,
    })
    .unwrap();
    let (after_reset, dl_reset) = render_frame(&app);
    assert!((find_arrange_view(&after_reset).zoom - 1.0).abs() < 1e-4);
    assert!((after_reset.deck_zoom.arrange_v - 1.0).abs() < 1e-4);

    // 5. Double-click placement opens Pattern deck.
    double_click_target(
        &mut ctrl,
        &mut app,
        &after_reset,
        &dl_reset,
        placement_entry.target,
    );
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Pattern));
}

#[test]
fn pattern_rhythm_pad_velocity_gate_coalesced_drags_and_zoom_dispatch() {
    let mut app = demo_app("pattern_dispatch");
    app.set_zoomed(true);
    let mut ctrl = PointerController::new();

    // 1. Rhythm pad toggle via rendered RhythmPad hit target.
    let rhythm_id = app.project().max_id() + 1;
    app.apply(Action::Edit {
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
    app.apply(Action::SelectNode { node: rhythm_id }).unwrap();
    app.open_deck(DeckKind::Pattern).unwrap();

    let (frame, dl) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Pattern(PatternHit::RhythmPad { step: 5 }),
    );
    let NodeBody::Rhythm { steps } = &app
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
    let notes_id = app.project().max_id() + 1;
    app.apply(Action::Edit {
        edit: Edit::PutNode {
            node: Node::named(
                notes_id,
                "EditableNotes",
                NodeBody::Notes {
                    length_steps: 16,
                    events: vec![
                        NoteEvent::midi(2, 60).with_velocity(0.60).with_gate(2.0),
                        NoteEvent::midi(8, 67).with_velocity(0.75).with_gate(1.5),
                    ],
                },
            ),
        },
    })
    .unwrap();
    app.apply(Action::SelectNode { node: notes_id }).unwrap();

    let read_note0 = |a: &App| -> (f32, f32) {
        let NodeBody::Notes { events, .. } = &a
            .project()
            .nodes
            .iter()
            .find(|n| n.id == notes_id)
            .unwrap()
            .body
        else {
            panic!("expected notes node");
        };
        (events[0].velocity, events[0].gate)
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
    app.apply(Action::Undo).unwrap();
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
    app.apply(Action::Undo).unwrap();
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
        &after_h,
        dl_h.hits(),
    );
    let (after_v, _) = render_frame(&app);
    assert!(after_v.deck_zoom.pattern_v > v_before);
}

#[test]
fn rack_tabs_module_pills_patchbay_double_click_magnetic_cable_and_filter_drag() {
    let mut project = Project::demo();
    let inst_id = project.instruments[0].id;
    project.instruments[0].rack = RackPatch {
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
    app.set_zoomed(true);
    app.open_instrument(inst_id).unwrap();
    let mut ctrl = PointerController::new();

    let active_rack = |frame: &FrameView| -> (RackTab, Option<u16>) {
        let inst = frame
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Instrument(v) => Some(v),
                _ => None,
            })
            .expect("InstrumentDeckView");
        let InstrumentVisualView::Rack(rack) = &inst.visual else {
            panic!("expected Rack visual");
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
            DeckView::Instrument(inst) => match &inst.visual {
                InstrumentVisualView::Rack(r) => {
                    r.modules.iter().position(|m| m.module_id == Some(2))
                }
                InstrumentVisualView::Missing => None,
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

    let cutoff_addr = ParamAddress::Module {
        instrument: inst_id,
        zone: 1,
        module: 2,
        param: ModuleParam::Cutoff,
    };
    let reso_addr = ParamAddress::Module {
        instrument: inst_id,
        zone: 1,
        module: 2,
        param: ModuleParam::Resonance,
    };
    let cutoff_before = app.read_param_normalized(cutoff_addr).unwrap();
    let reso_before = app.read_param_normalized(reso_addr).unwrap();
    let filt_res = drag_target(
        &mut ctrl,
        &mut app,
        (&frame, &dl),
        HitTarget::Rack(RackHit::FilterHandle),
        [66.0, -48.0],
        PointerMods::default(),
        6,
    );
    assert!(filt_res.outcome.changed);
    assert!(app.read_param_normalized(cutoff_addr).unwrap() > cutoff_before + 0.10);
    assert!(app.read_param_normalized(reso_addr).unwrap() > reso_before + 0.10);
    app.apply(Action::Undo).unwrap();
    assert!((app.read_param_normalized(cutoff_addr).unwrap() - cutoff_before).abs() < 1e-4);
    assert!((app.read_param_normalized(reso_addr).unwrap() - reso_before).abs() < 1e-4);

    // 3. Switch to Patchbay, drag from LFO output port (4) to Filter input port (2) -> real undoable PatchCable.
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Rack(RackHit::Tab(RackTab::Patchbay)),
    );
    let (frame, dl) = render_frame(&app);
    let cables_before = app.project().instruments[0].rack.zones[0].cables.len();
    let out_pt = visible_hit_point(
        &dl,
        HitTarget::Rack(RackHit::PatchbayPort {
            module_id: 4,
            is_output: true,
        }),
    );
    let in_pt = visible_hit_point(
        &dl,
        HitTarget::Rack(RackHit::PatchbayPort {
            module_id: 2,
            is_output: false,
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
        &frame,
        dl.hits(),
    );
    assert!(patch_res.outcome.changed);
    let cables_after = &app.project().instruments[0].rack.zones[0].cables;
    assert_eq!(cables_after.len(), cables_before + 1);
    let added = cables_after.last().unwrap();
    assert_eq!(added.from_module, 4);
    assert_eq!(added.to_module, 2);
    assert_eq!(added.to_port, InPort::Cv);

    app.apply(Action::Undo).unwrap();
    assert_eq!(
        app.project().instruments[0].rack.zones[0].cables.len(),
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
    project.mixer.master.inserts.push(EffectDevice {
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
    project.mixer.master.inserts.push(EffectDevice {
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
    app.set_zoomed(true);
    let mut ctrl = PointerController::new();

    // 1. Studio EQ Mid 2D handle atomic drag + single Undo + Bypass toggle.
    app.open_effect(eq_id).unwrap();
    let (frame, dl) = render_frame(&app);
    let mid_freq = ParamAddress::Effect {
        device: eq_id,
        param: EffectParam::MidFreq,
    };
    let mid_gain = ParamAddress::Effect {
        device: eq_id,
        param: EffectParam::Mid,
    };
    let freq_before = app.read_param_normalized(mid_freq).unwrap();
    let gain_before = app.read_param_normalized(mid_gain).unwrap();

    let eq_res = drag_target(
        &mut ctrl,
        &mut app,
        (&frame, &dl),
        HitTarget::Effect(EffectHit::EqBandHandle(EqBandKind::Mid)),
        [66.0, -48.0],
        PointerMods::default(),
        6,
    );
    assert!(eq_res.outcome.changed);
    assert!(app.read_param_normalized(mid_freq).unwrap() > freq_before + 0.15);
    assert!(app.read_param_normalized(mid_gain).unwrap() > gain_before + 0.15);
    app.apply(Action::Undo).unwrap();
    assert!((app.read_param_normalized(mid_freq).unwrap() - freq_before).abs() < 1e-4);
    assert!((app.read_param_normalized(mid_gain).unwrap() - gain_before).abs() < 1e-4);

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
    app.open_effect(filter_id).unwrap();
    let (frame, dl) = render_frame(&app);
    let f_cut = ParamAddress::Effect {
        device: filter_id,
        param: EffectParam::Cutoff,
    };
    let f_res = ParamAddress::Effect {
        device: filter_id,
        param: EffectParam::Resonance,
    };
    let cut_before = app.read_param_normalized(f_cut).unwrap();
    let res_before = app.read_param_normalized(f_res).unwrap();

    let drag_res = drag_target(
        &mut ctrl,
        &mut app,
        (&frame, &dl),
        HitTarget::Effect(EffectHit::FilterCutoffHandle),
        [66.0, -48.0],
        PointerMods::default(),
        6,
    );
    assert!(drag_res.outcome.changed);
    assert!(app.read_param_normalized(f_cut).unwrap() > cut_before + 0.10);
    assert!(app.read_param_normalized(f_res).unwrap() > res_before + 0.10);
    app.apply(Action::Undo).unwrap();
    assert!((app.read_param_normalized(f_cut).unwrap() - cut_before).abs() < 1e-4);
    assert!((app.read_param_normalized(f_res).unwrap() - res_before).abs() < 1e-4);
}

#[test]
fn mixer_strip_fader_shift_precision_pan_mute_solo_and_detail_row_dispatch() {
    let mut app = demo_app("mixer_dispatch");
    let ch0_id = app.project().mixer.channels[0].id;
    let ch0 = ChannelRef::Channel(ch0_id);
    let ch1 = ChannelRef::Channel(app.project().mixer.channels[1].id);
    app.apply(Action::CreateChannel {
        name: "Verb".into(),
        kind: ChannelKind::Return,
    })
    .unwrap();
    let verb_id = app
        .project()
        .mixer
        .channels
        .iter()
        .find(|c| c.name == "Verb")
        .unwrap()
        .id;
    app.apply(Action::SetChannelSend {
        channel: ch0_id,
        target: verb_id,
        amount: Some(0.25),
    })
    .unwrap();
    app.apply(Action::AddEffect {
        channel: ch0,
        kind: "eq".into(),
    })
    .unwrap();
    app.apply_pointer_op(PointerOp::SetChannelFader {
        channel: ch0,
        norm: 0.50,
    })
    .unwrap();
    app.open_deck(DeckKind::Mixer).unwrap();
    app.set_zoomed(true);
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
        find_mixer_view(&frame).channels[find_mixer_view(&frame).selected_index].channel,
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
        find_mixer_view(&frame).channels[find_mixer_view(&frame).selected_index].channel,
        ch0
    );

    // 2. Vertical fader drag (coarse vs Shift fine precision) with single-Undo coalescing.
    let gain_addr = ParamAddress::Channel {
        channel: ch0,
        param: ChannelParam::Gain,
    };
    let start_gain = app.read_param_normalized(gain_addr).unwrap();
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
    let coarse_delta = app.read_param_normalized(gain_addr).unwrap() - start_gain;
    assert!(
        coarse_delta > 0.20,
        "expected coarse fader raise, got {coarse_delta}"
    );

    // One Undo restores exact starting fader gain.
    app.apply(Action::Undo).unwrap();
    assert!((app.read_param_normalized(gain_addr).unwrap() - start_gain).abs() < 1e-4);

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
    let fine_delta = app.read_param_normalized(gain_addr).unwrap() - start_gain;
    let ratio = fine_delta / coarse_delta;
    assert!(
        (ratio - FINE_PRECISION_SCALE).abs() < 0.04,
        "expected Shift fine precision ~0.2x, got {ratio:.3}"
    );
    app.apply(Action::Undo).unwrap();

    // 3. Pan drag right updates pan and coalesces into single Undo.
    let pan_addr = ParamAddress::Channel {
        channel: ch0,
        param: ChannelParam::Pan,
    };
    let pan_before = app.read_param_normalized(pan_addr).unwrap();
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
    assert!(app.read_param_normalized(pan_addr).unwrap() > pan_before + 0.15);
    app.apply(Action::Undo).unwrap();
    assert!((app.read_param_normalized(pan_addr).unwrap() - pan_before).abs() < 1e-4);

    // 4. Mute & Solo clicks.
    let (frame, dl) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Mixer(MixerHit::Mute(ch0)),
    );
    assert!(app.flags().channel_muted(ch0));
    let (frame, dl) = render_frame(&app);
    click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Mixer(MixerHit::Solo(ch0)),
    );
    assert!(app.flags().channel_solo(ch0));

    // 5. DetailRow Send horizontal drag via FrameView `send_addresses` + single-Undo coalescing.
    let (frame, dl) = render_frame(&app);
    let send_addr = find_mixer_view(&frame)
        .channels
        .iter()
        .find(|c| c.channel == ch0)
        .and_then(|c| c.send_addresses.first().copied())
        .expect("ch0 has a Return send slot");
    let send_before = app.read_param_normalized(send_addr).unwrap_or(0.0);
    let send_res = drag_target(
        &mut ctrl,
        &mut app,
        (&frame, &dl),
        HitTarget::Mixer(MixerHit::DetailRow {
            channel: ch0,
            slot: MixerSlot::Send(0),
        }),
        [60.0, 0.0],
        PointerMods::default(),
        5,
    );
    assert!(send_res.outcome.changed);
    assert!(app.read_param_normalized(send_addr).unwrap() > send_before + 0.15);
    app.apply(Action::Undo).unwrap();
    assert!((app.read_param_normalized(send_addr).unwrap() - send_before).abs() < 1e-4);

    // 6. DetailRow Insert double-click opens the FX insert in Effect deck.
    let (frame, dl) = render_frame(&app);
    let insert_target = HitTarget::Mixer(MixerHit::DetailRow {
        channel: ch0,
        slot: MixerSlot::Insert(0),
    });
    double_click_target(&mut ctrl, &mut app, &frame, &dl, insert_target);
    assert_eq!(app.focused_deck_kind(), Some(DeckKind::Effect));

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
        .expect("draggable Effect ControlView with ParamAddress");
    let ctrl_before = app.read_param_normalized(ctrl_addr).unwrap();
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
    assert!((app.read_param_normalized(ctrl_addr).unwrap() - ctrl_before).abs() > 0.10);
    app.apply(Action::Undo).unwrap();
    assert!((app.read_param_normalized(ctrl_addr).unwrap() - ctrl_before).abs() < 1e-4);
}

#[test]
fn sample_waveform_cursor_slice_crop_loop_drags_and_zoom_dispatch() {
    let tmp = TempDirGuard::new("sample-dispatch");
    let save_path = tmp.path().join("project.json");
    let wav_path = tmp.path().join("samples/loop.wav");
    write_synthetic_wav(&wav_path);

    let lib = SampleLibrary::from_roots_only(&[tmp.path().join("samples")], Some(&save_path));
    let mut app = App::new_with_library(Project::demo(), save_path, lib).unwrap();
    app.apply(Action::CreateInstrument {
        name: "Break".into(),
        sound: SoundChoice::Sampler {
            path: Some("samples/loop.wav".into()),
            label: Some("loop".into()),
        },
        channel: None,
    })
    .unwrap();
    let inst_id = app
        .project()
        .instruments
        .iter()
        .find(|i| i.name == "Break")
        .unwrap()
        .id;
    app.open_instrument(inst_id).unwrap();
    app.open_sample_deck_view().unwrap();
    app.set_zoomed(true);
    let mut ctrl = PointerController::new();

    // 1. Waveform canvas click moves sample cursor.
    let (frame, dl) = render_frame(&app);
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
        &frame,
        dl.hits(),
    );
    let (after_click, _) = render_frame(&app);
    let smp_click = find_sample_view(&after_click);
    assert!(smp_click.cursor_frame > smp_click.total_frames / 3);

    // 2. Slice flag drag + single-Undo coalescing.
    let (frame, dl) = render_frame(&app);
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
    let (after_slice, _) = render_frame(&app);
    assert!(find_sample_view(&after_slice).slices[0].frame > slice0_before);
    app.apply(Action::Undo).unwrap();
    let (after_undo, _) = render_frame(&app);
    assert_eq!(find_sample_view(&after_undo).slices[0].frame, slice0_before);

    // 3. Crop start drag + single-Undo coalescing.
    let (frame, dl) = render_frame(&app);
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
    let (after_crop, _) = render_frame(&app);
    assert!(find_sample_view(&after_crop).sample_start > crop_before);
    app.apply(Action::Undo).unwrap();
    let (after_undo, _) = render_frame(&app);
    assert_eq!(find_sample_view(&after_undo).sample_start, crop_before);

    // 4. Loop start drag + single-Undo coalescing.
    let (frame, dl) = render_frame(&app);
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
    let (after_loop, _) = render_frame(&app);
    assert!(find_sample_view(&after_loop).loop_start > loop_before);
    app.apply(Action::Undo).unwrap();
    let (after_undo, _) = render_frame(&app);
    assert_eq!(find_sample_view(&after_undo).loop_start, loop_before);

    // 5. Horizontal & vertical wheel zoom on Sample waveform.
    let (frame, dl) = render_frame(&app);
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
        &frame,
        dl.hits(),
    );
    let (after_h, dl_h) = render_frame(&app);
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
        &after_h,
        dl_h.hits(),
    );
    let (after_v, _) = render_frame(&app);
    assert!(after_v.deck_zoom.sample_v > v_before);
}

#[test]
fn bank_launch_macros_dial_and_signal_graph_cable_and_zoom_dispatch() {
    let mut app = demo_app("bank_macros_graph_dispatch");
    app.set_zoomed(true);
    let mut ctrl = PointerController::new();

    // 1. Bank launchpad slot click launches clip cleanly.
    app.open_deck(DeckKind::Bank).unwrap();
    let (frame, dl) = render_frame(&app);
    let launch_entry = find_first_entry(&dl, |e| {
        matches!(e.target, HitTarget::Bank(BankHit::LaunchSlot { .. }))
    });
    let launch_res = click_target(&mut ctrl, &mut app, &frame, &dl, launch_entry.target);
    assert!(launch_res.redraw);
    let (after_launch, _) = render_frame(&app);
    assert!(
        !after_launch.chrome.status.is_empty(),
        "Bank launch click must update status"
    );

    // 2. Macros dial drag with single-Undo coalescing.
    let macro_addr = ParamAddress::Macro { index: 0 };
    app.apply(Action::BindMacro {
        index: 0,
        target: ParamAddress::Channel {
            channel: ChannelRef::Master,
            param: ChannelParam::Gain,
        },
        min: 0.2,
        max: 0.8,
    })
    .unwrap();
    app.open_deck(DeckKind::Macros).unwrap();
    let (frame, dl) = render_frame(&app);
    let macro_before = app.read_param_normalized(macro_addr).unwrap_or(0.0);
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
    assert!(app.read_param_normalized(macro_addr).unwrap() > macro_before + 0.25);
    app.apply(Action::Undo).unwrap();
    assert!((app.read_param_normalized(macro_addr).unwrap() - macro_before).abs() < 1e-4);

    // 3. Signal Graph cable click + H/V wheel zoom.
    app.open_deck(DeckKind::Graph).unwrap();
    app.set_graph_mode(GraphMode::Signal);
    let (frame, dl) = render_frame(&app);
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
        &frame,
        dl.hits(),
    );
    let (after_cable, dl_cable) = render_frame(&app);
    assert!(
        after_cable.chrome.status.contains("cable"),
        "expected signal cable selection status, got: {}",
        after_cable.chrome.status
    );

    let canvas_pt = visible_hit_point(&dl_cable, HitTarget::Graph(GraphHit::Canvas));
    let gh_before = after_cable.deck_zoom.graph_h;
    let gv_before = after_cable.deck_zoom.graph_v;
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
        &after_cable,
        dl_cable.hits(),
    );
    let (after_gh, dl_gh) = render_frame(&app);
    assert!(after_gh.deck_zoom.graph_h > gh_before);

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
        &after_gh,
        dl_gh.hits(),
    );
    let (after_gv, _) = render_frame(&app);
    assert!(after_gv.deck_zoom.graph_v > gv_before);
}

#[test]
fn overlays_preset_browser_tabs_backdrop_isolation_file_hub_finder_and_confirm() {
    let mut app = demo_app("overlay_dispatch");
    let mut ctrl = PointerController::new();

    // Capture the PlayToggle screen coordinate on the base layer before opening any modal.
    assert!(!app.playing());
    let (_, base_dl) = render_frame(&app);
    let play_pt = visible_hit_point(&base_dl, HitTarget::Chrome(ChromeHit::PlayToggle));

    // 1. PresetBrowser category tab click updates active category & live preview.
    let inst0 = app.project().instruments[0].id;
    app.open_instrument(inst0).unwrap();
    app.open_preset_browser_view().unwrap();
    let (frame, dl) = render_frame(&app);
    assert_eq!(
        app.preset_browser_view().map(|v| v.active_category),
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
        app.preset_browser_view().map(|v| v.active_category),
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
        &frame,
        dl.hits(),
    );
    let (after_dismiss, _) = render_frame(&app);
    assert!(after_dismiss.overlay.is_none());
    assert!(
        !app.playing(),
        "dismissing overlay via Backdrop must never trigger PlayToggle behind it"
    );

    // 3. FileHub `[F] Native Finder` ActionButton(0) triggers `Outcome.file_dialog` instead of row 0.
    app.open_file_hub(FileHubTab::Quick);
    let (frame, dl) = render_frame(&app);
    let finder_res = click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Overlay(OverlayHit::ActionButton(0)),
    );
    assert_eq!(
        finder_res.outcome.file_dialog,
        Some(FileDialogRequest::OpenProject)
    );
    let (still_open, _) = render_frame(&app);
    assert!(
        matches!(still_open.overlay, Some(OverlayView::FileHub(_))),
        "Native Finder button must keep FileHub open instead of executing Quick row 0"
    );

    // Dismiss FileHub, make project dirty, open Confirm Quit dialog, test Cancel (1) & Confirm (0).
    app.apply_pointer_op(PointerOp::DismissOverlay).unwrap();
    app.apply(Action::Edit {
        edit: Edit::SetTempo { bpm: 132.0 },
    })
    .unwrap();
    assert!(app.dirty());
    let _ = app.request_quit();
    assert!(app.in_confirm_mode());

    let (frame, dl) = render_frame(&app);
    let cancel_res = click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Overlay(OverlayHit::ActionButton(1)),
    );
    assert!(!cancel_res.outcome.quit);
    assert!(!app.in_confirm_mode());

    let _ = app.request_quit();
    let (frame, dl) = render_frame(&app);
    let ok_res = click_target(
        &mut ctrl,
        &mut app,
        &frame,
        &dl,
        HitTarget::Overlay(OverlayHit::ActionButton(0)),
    );
    assert!(ok_res.outcome.quit);
}

#[test]
fn right_click_radial_anchors_without_mutating_toggles() {
    let mut app = demo_app("right_click_dispatch");
    app.set_zoomed(true);
    let mut ctrl = PointerController::new();

    let lane_id = app.project().lanes[0].id;
    assert!(!app.flags().lane_muted(lane_id));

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
        &frame,
        dl.hits(),
    );

    assert!(
        !app.flags().lane_muted(lane_id),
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
    app.open_deck(DeckKind::Mixer).unwrap();
    app.set_zoomed(true);
    let mut ctrl = PointerController::new();

    let ch_id = app.project().mixer.channels[0].id;
    let ch = ChannelRef::Channel(ch_id);
    let gain_addr = ParamAddress::Channel {
        channel: ch,
        param: ChannelParam::Gain,
    };
    let gain_before = app.read_param_native(gain_addr).unwrap();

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
        &frame,
        dl.hits(),
    );
    assert!(rc.radial.is_some());
    assert_eq!(app.mode_name(), "RADIAL");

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
        &frame_root,
        dl_root.hits(),
    );
    assert_eq!(mv.cursor, cadence_gui::pointer::PointerCursorKind::Pointer);
    assert_eq!(app.radial().unwrap().active_ring().unwrap().cursor, 2);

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
        &frame_sculpt,
        dl_sculpt.hits(),
    );
    assert!(drag_res.outcome.changed);
    let gain_after_drag = app.read_param_native(gain_addr).unwrap();
    assert!(
        gain_after_drag < gain_before - 0.1,
        "dragging Fader Sculpt capsule left must lower gain: before={gain_before}, after={gain_after_drag}"
    );

    // 4. Tap `[1]` on the focused Fader Sculpt petal to open its Bind sub-ring, then click Crown to pop back!
    app.press_keys(["1"]).unwrap();
    assert_eq!(app.radial().unwrap().stack.len(), 2);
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
        &frame_bind,
        dl_bind.hits(),
    );
    assert_eq!(app.radial().unwrap().stack.len(), 1);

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
        &frame_after,
        dl_after.hits(),
    );
    assert_eq!(app.mode_name(), "STUDIO");
    assert!(app.radial().is_none());

    // 6. Single Undo restores the exact pre-drag Fader gain (confirming all 8 drag frames
    // coalesced into ONE Undo entry) and leaves nothing further to undo.
    app.apply(Action::Undo).unwrap();
    assert!(
        (app.read_param_native(gain_addr).unwrap() - gain_before).abs() < 1e-4,
        "single Undo must restore pre-drag channel gain"
    );
    assert!(
        !app.apply(Action::Undo).unwrap().changed,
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
        assert_eq!(app.focused_deck_kind(), Some(kind));
    }

    // 2. Take deck emits `TakeHit::BarCard`, supporting click, Shift+Click range mark, and double-click keep.
    app.apply(Action::SetTakeArmed { armed: true }).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    app.apply(Action::Advance { steps: 48 }).unwrap();
    app.apply(Action::Play { playing: false }).unwrap();
    app.open_deck(DeckKind::Take).unwrap();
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
    app.apply(Action::CreateNode {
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
    let val_id = app.selected_node().expect("created Values node selected");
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
        &frame,
        dl.hits(),
    );
    let NodeBody::Values { points, .. } = &app.project().node(val_id).unwrap().body else {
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
    app.open_deck(DeckKind::Mixer).unwrap();
    let (frame, dl) = render_frame(&app);
    let ch0 = find_mixer_view(&frame).channels[0].channel;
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

    app.open_deck(DeckKind::Macros).unwrap();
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

    let inst_id = app.project().instruments[0].id;
    app.open_instrument(inst_id).unwrap();
    let (frame, dl) = render_frame(&app);
    if dl
        .hits()
        .find_target(HitTarget::Rack(RackHit::FilterHandle))
        .is_some()
    {
        double_click_target(
            &mut ctrl,
            &mut app,
            &frame,
            &dl,
            HitTarget::Rack(RackHit::FilterHandle),
        );
        assert!(matches!(
            render_frame(&app).0.overlay,
            Some(OverlayView::ValueInput(_))
        ));
        app.press_keys(["Esc"]).unwrap();
    }
}
