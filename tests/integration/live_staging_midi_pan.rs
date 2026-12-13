//! Integration tests for live staging, MIDI CC automation recording, MIDI Learn
//! parity, Smart Macro banks, MIDI pad LEDs/config persistence, and stereo pan automation.
use cadence_app::host_io::{HostIo, MemoryHostIo};
use cadence_app::view::{DeckView, GraphEdgeKind, GraphTarget};
use cadence_app::FileLookup;
use cadence_app::StudioCommand;
use cadence_app::{
    workflow::SoundChoice, App, ControlTarget, DeckKind, DevicesTab, KeyStep, StageChoice,
};
use cadence_core::live::{Change, StagedChange};
use cadence_core::material::{
    Boundary, Id, Launchable, Modulation, Node, NodeBody, PhaseMode, Project, ValuePoint, ValueUnit,
};
use cadence_core::midi_map::{MidiMapping, MidiPadMode, MidiSource, MidiTarget, MidiValueMode};
use cadence_core::mixer::{EffectParam, MixerParamTarget, OutParam, RackRef, RackRole};
use cadence_core::params::{InstrumentParam, ModuleParam, ParamRef, ValueMode};
use cadence_core::rack::RackTemplate;
use cadence_core::runtime::{AudioSnapshot, MidiMessage};
use cadence_engine::audio::render_schedule_pcm;
use std::path::PathBuf;
use std::sync::Arc;

fn demo_app() -> App {
    let mut app = App::new_in_memory(Project::demo(), PathBuf::from("live_staging.json")).unwrap();
    let drums = lane_id(&app, "Drums");
    let pulse = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("Pulse"))
        .unwrap()
        .id;
    app.author(cadence_app::ScoreEdit::AddLaunchable {
        lane: drums,
        entry: Launchable {
            node: pulse,
            phase: PhaseMode::Restart,
            offset_steps: 0,
        },
    })
    .unwrap();
    app
}

fn lane_id(app: &App, name: &str) -> Id {
    app.document()
        .project()
        .lanes
        .iter()
        .find(|l| l.name == name)
        .unwrap()
        .id
}

fn keys<I, S>(app: &mut App, seq: I)
where
    I: IntoIterator<Item = S>,
    S: Into<KeyStep>,
{
    app.press_keys(seq).unwrap();
}

fn frame(app: &App) -> cadence_app::view::FrameView {
    let snap = AudioSnapshot {
        absolute_step: app.playback().performance().next_step,
        playing: app.playback().playing(),
        sample_rate: 48_000,
        ..AudioSnapshot::default()
    };
    app.frame_view(&snap, "test")
}

fn slice_rms_lr(pcm: &[[i16; 2]], start_frac: f64, end_frac: f64) -> (f32, f32) {
    let a = ((pcm.len() as f64) * start_frac) as usize;
    let b = (((pcm.len() as f64) * end_frac) as usize).min(pcm.len());
    let mut sum_l = 0.0_f64;
    let mut sum_r = 0.0_f64;
    let n = (b.saturating_sub(a)).max(1) as f64;
    for &[l, r] in &pcm[a..b] {
        let lf = f64::from(l) / 32768.0;
        let rf = f64::from(r) / 32768.0;
        sum_l += lf * lf;
        sum_r += rf * rf;
    }
    ((sum_l / n).sqrt() as f32, (sum_r / n).sqrt() as f32)
}

#[test]
fn live_staging_s_key_queues_launches_releases_mutes_solos_section_jump_and_fires_atomically() {
    let mut app = demo_app();
    let lead = lane_id(&app, "Lead");
    let bass = lane_id(&app, "Bass");
    let drums = lane_id(&app, "Drums");
    let motion_id = app
        .document()
        .project()
        .sections
        .iter()
        .find(|s| s.name == "Motion")
        .unwrap()
        .id;

    // 1. First `Alt+Enter` enters staging; second `Alt+Enter` with 0 changes exits cleanly with "Exited staging".
    keys(&mut app, ["Alt+Enter"]);
    assert_eq!(app.playback().stage().changes().map(<[_]>::len), Some(0));
    keys(&mut app, ["Alt+Enter"]);
    assert!(app.playback().stage().changes().is_none());
    assert_eq!(app.status(), "Exited staging");

    // Start playing and launch Drums override now so we can stage releasing it.
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    let pulse_entry = app.document().project().lane(drums).unwrap().launch[0];
    app.live(cadence_app::LiveOp::Launch {
        lane: drums,
        entry: pulse_entry,
        at: Some(Boundary::Now),
    })
    .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 4 }).unwrap();
    assert!(app.playback().performance().lane_state(drums).is_some());
    assert!(app.playback().performance().pending().is_empty());

    // 2. Enter staging via `Alt+Enter`, queue Launch (Lead slot 2), Release (Drums), Mute (Bass),
    // Solo (Lead), and Section jump (Alt-2 -> Motion).
    let rev_before = app.document().revision();
    keys(
        &mut app,
        [
            "Alt+Enter",
            "Alt+q",
            "2",
            "Alt+e",
            "Alt+x",
            "Alt+w",
            "Alt+m",
            "Alt+q",
            "Alt+s",
            "Alt+2",
        ],
    );
    assert_eq!(
        app.document().revision(),
        rev_before,
        "staging never alters song rev"
    );
    assert!(
        app.playback().performance().pending().is_empty(),
        "staged gestures must not enqueue pending until fired"
    );
    assert!(!app.document().flags().lane_muted(bass));
    assert!(!app.document().flags().lane_solo(lead));
    assert_eq!(app.playback().stage().changes().unwrap().len(), 5);
    assert_eq!(app.playback().stage().staged_section(), Some(motion_id));

    // Keyboard, palette and typed Undo each pop one gesture, preserving the authored drum slot.
    let launches = app.document().project().lane(drums).unwrap().launch.clone();
    let staged = app.playback().stage().changes().unwrap().to_vec();
    keys(&mut app, ["Ctrl+z"]);
    assert_eq!(app.playback().stage().changes().unwrap(), &staged[..4]);
    assert_eq!(app.playback().stage().staged_section(), None);
    assert_eq!(
        app.playback()
            .staged_landing(app.editor().workspace().arrange().step)
            .map(|landing| landing.song_step),
        Some(16)
    );
    keys(
        &mut app,
        [KeyStep::text("`undo last change"), "Enter".into()],
    );
    assert_eq!(app.playback().stage().changes().unwrap(), &staged[..3]);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(app.playback().stage().changes().unwrap(), &staged[..2]);
    assert_eq!(app.document().revision(), rev_before);
    assert_eq!(
        app.document().project().lane(drums).unwrap().launch,
        launches
    );

    keys(&mut app, ["Alt+w", "Alt+m", "Alt+q", "Alt+s", "Alt+2"]);
    assert_eq!(app.playback().stage().changes().unwrap(), staged);
    assert_eq!(app.playback().stage().staged_section(), Some(motion_id));

    app.studio(StudioCommand::GoDeck(DeckKind::Bank)).unwrap();
    let fv = frame(&app);
    assert_eq!(fv.chrome.staged_count, Some(5));
    let arr = fv
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Arrange(v) => Some(v),
            _ => None,
        })
        .expect("Arrange view");
    assert!(arr.staging_active);
    assert_eq!(arr.staged_boundary_step, Some(64));
    assert!(arr.sections.iter().any(|s| s.id == motion_id && s.staged));
    let arr_lead = arr.lanes.iter().find(|l| l.id == lead).unwrap();
    assert_eq!(arr_lead.staged_solo, Some(true));
    assert!(arr_lead
        .staged
        .iter()
        .any(|m| m.step == 64 && !m.is_release));
    let arr_bass = arr.lanes.iter().find(|l| l.id == bass).unwrap();
    assert_eq!(arr_bass.staged_mute, Some(true));
    let arr_drums = arr.lanes.iter().find(|l| l.id == drums).unwrap();
    assert!(arr_drums
        .staged
        .iter()
        .any(|m| m.step == 64 && m.is_release));
    let staged_lead = app
        .playback()
        .staged_landing(app.editor().workspace().arrange().step)
        .and_then(|l| l.on_lane(lead))
        .into_iter()
        .collect::<Vec<_>>();
    let staged_drums = app
        .playback()
        .staged_landing(app.editor().workspace().arrange().step)
        .and_then(|l| l.on_lane(drums))
        .into_iter()
        .collect::<Vec<_>>();

    let bank = fv
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Bank(v) => Some(v),
            _ => None,
        })
        .expect("Bank view");
    assert_eq!(bank.staging_count, Some(5));
    assert!(bank.sections.iter().any(|s| s.name == "Motion" && s.staged));
    let b_lead = bank.lanes.iter().find(|l| l.lane_id == lead).unwrap();
    assert_eq!(b_lead.staged_solo, Some(true));
    assert!(b_lead.launches[1].staged_launch);
    let b_drums = bank.lanes.iter().find(|l| l.lane_id == drums).unwrap();
    assert!(b_drums.staged_release);
    assert!(b_drums.launches[0].staged_release);

    // Holding Alt+Enter must leave review open. Esc returns to staging.
    keys(
        &mut app,
        [
            KeyStep::stroke("Alt+Enter"),
            KeyStep::event("Alt+Enter", cadence_app::KeyEventKind::Repeat),
        ],
    );
    assert_eq!(
        app.editor().overlays().radial().unwrap().leader(),
        Some(cadence_app::RadialLeader::Stage)
    );
    assert!(app.playback().performance().pending().is_empty());
    keys(&mut app, ["Esc"]);
    assert_eq!(app.playback().stage().changes().unwrap(), staged);

    // Choosing review in the palette needs a separate confirmation to fire.
    keys(
        &mut app,
        [KeyStep::text("`review staged changes"), "Enter".into()],
    );
    assert_eq!(
        app.editor().overlays().radial().unwrap().leader(),
        Some(cadence_app::RadialLeader::Stage)
    );
    assert_eq!(app.playback().stage().changes().unwrap(), staged);
    assert!(app.playback().performance().pending().is_empty());
    keys(&mut app, ["Enter"]);
    assert!(app.playback().stage().changes().is_none());
    assert_eq!(app.playback().pending_on_lane(lead), staged_lead);
    assert_eq!(app.playback().pending_on_lane(drums), staged_drums);
    assert!(
        !app.playback().performance().pending().is_empty(),
        "fired staged changes wait for bar 2"
    );
    assert!(
        app.playback()
            .performance()
            .pending()
            .iter()
            .all(|p| p.at == 16),
        "all staged changes including section jump must share exact boundary step 16: {:?}",
        app.playback()
            .performance()
            .pending()
            .iter()
            .map(|p| (p.at, &p.label))
            .collect::<Vec<_>>()
    );
    assert!(app
        .playback()
        .performance()
        .pending()
        .iter()
        .any(|p| matches!(p.change, Change::Timeline { segment } if segment.song == 64)));

    // 5. Advance across step 16 -> every staged change lands together atomically!
    app.live(cadence_app::LiveOp::Advance { steps: 13 })
        .unwrap();
    assert!(app.playback().performance().pending().is_empty());
    assert!(app.playback().performance().lane_state(lead).is_some());
    assert!(app.playback().performance().lane_state(drums).is_none());
    assert!(app.document().flags().lane_muted(bass));
    assert!(app.document().flags().lane_solo(lead));
    assert_eq!(
        app.playback().song_step_heard(),
        64,
        "staged section jump landed at bar 2 (step 16) -> Motion starts at song step 64"
    );
}

#[test]
fn live_staging_esc_unstage_jam_s_and_alt_enter_prefix_all_work() {
    let mut app = demo_app();
    let bass = lane_id(&app, "Bass");
    let lead = lane_id(&app, "Lead");
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 4 }).unwrap();

    // 1. Studio `Esc` discards staged changes without leaving Arrange or applying them.
    keys(&mut app, ["Alt+Enter", "Alt+w", "Alt+m", "Alt+2"]);
    assert_eq!(app.playback().stage().changes().unwrap().len(), 2);
    keys(&mut app, ["Esc"]);
    assert!(app.playback().stage().changes().is_none());
    assert!(!app.document().flags().lane_muted(bass));
    assert!(app.playback().performance().pending().is_empty());

    // 2. FinishStaging(Discard) discards staged changes cleanly.
    keys(&mut app, ["Alt+Enter", "Alt+q", "1"]);
    assert_eq!(app.playback().stage().changes().unwrap().len(), 1);
    app.live(cadence_app::LiveOp::FinishStaging {
        choice: StageChoice::Discard,
    })
    .unwrap();
    assert!(app.playback().stage().changes().is_none());
    assert!(app.playback().performance().pending().is_empty());

    // 3. In Jam mode, `S` plays accented C# (never shadowing NOTE_KEYS!), while `Alt-Enter`
    // enters staging, collects section jump `2` + lane launch `q1`, and `Enter` fires!
    keys(&mut app, ["Ctrl+j"]);
    assert!(app.bindings().jamming());
    let accented_cs = app
        .key(cadence_app::KeyEvent::new(
            cadence_app::KeyCode::Char('S'),
            cadence_app::KeyModifiers::SHIFT,
        ))
        .unwrap();
    assert!(
        app.playback().stage().changes().is_none(),
        "Jam Shift+S must play accented C#, NOT shadow NOTE_KEYS with staging"
    );
    let [cadence_app::LiveNoteEvent::On(note)] = accented_cs.live_notes.as_slice() else {
        panic!("expected an accented note")
    };
    assert_eq!(note.midi % 12, 1); // C#
    assert!((note.velocity - 1.0).abs() < 1e-6);

    keys(&mut app, ["Alt+Enter", "2", "q", "1"]);
    assert!(app.bindings().jamming());
    assert_eq!(
        app.playback().stage().changes().unwrap(),
        &[
            StagedChange::JumpSection {
                section: app.document().project().sections[1].id
            },
            StagedChange::Launch {
                lane: lead,
                entry: app.document().project().lane(lead).unwrap().launch[0],
            },
        ]
    );
    keys(&mut app, ["Enter"]);
    assert!(app.bindings().jamming());
    assert!(app.playback().stage().changes().is_none());
    assert!(app
        .playback()
        .performance()
        .pending()
        .iter()
        .all(|p| p.at == 16));
    assert_eq!(app.playback().performance().pending().len(), 2);
    keys(&mut app, ["Esc"]);
    assert!(!app.bindings().jamming());
}

#[test]
fn live_midi_cc_recording_creates_overdubs_and_undoes_synth_effect_gain_pan_and_pitchbend() {
    let mut app = demo_app();
    let saw_id = app.document().project().racks[0].id;
    let delay_dev_id = app.document().project().racks[4].chain[0].id;
    let saw_rack = RackRef::Rack(saw_id);
    let bass_rack_id = app.document().project().racks[1].id;
    let bass_rack = RackRef::Rack(bass_rack_id);
    let orig_bass_gain = app
        .document()
        .project()
        .rack(bass_rack_id)
        .unwrap()
        .out()
        .gain();

    // Bind explicit MIDI CC & PitchBend mappings across Rack Module, Effect, OutGain, OutPan, and MasterGain.
    // On `Project::demo()`, rack 0 ("Saw") has Filter module #4 in zone #1.
    let saw_cutoff_param = InstrumentParam::Module {
        zone: 1,
        module: 4,
        param: ModuleParam::Cutoff,
    };
    let saw_res_param = InstrumentParam::Module {
        zone: 1,
        module: 4,
        param: ModuleParam::Resonance,
    };
    assert_eq!(
        InstrumentParam::parse_for_rack(
            "cutoff",
            app.document().project().racks[0].voice_patch().unwrap(),
            true
        ),
        Some(saw_cutoff_param)
    );
    app.apply_config(cadence_core::config::UserConfig {
        midi_pickup: false,
        midi_mappings: vec![
            MidiMapping::new(
                1,
                MidiSource::Cc {
                    channel: Some(0),
                    cc: 74,
                },
                MidiValueMode::Absolute,
                MidiTarget::FocusedMacro { slot: 0 }, // Saw Filter Cutoff
            ),
            MidiMapping::new(
                2,
                MidiSource::Cc {
                    channel: Some(0),
                    cc: 20,
                },
                MidiValueMode::Absolute,
                MidiTarget::Param {
                    address: ParamRef::Effect {
                        device: delay_dev_id,
                        param: EffectParam::Feedback,
                    },
                },
            ),
            MidiMapping::new(
                3,
                MidiSource::Cc {
                    channel: Some(0),
                    cc: 21,
                },
                MidiValueMode::Absolute,
                MidiTarget::LaneGain { lane_index: 1 }, // Bass OutGain
            ),
            MidiMapping::new(
                4,
                MidiSource::Cc {
                    channel: Some(0),
                    cc: 22,
                },
                MidiValueMode::Absolute,
                MidiTarget::Param {
                    address: ParamRef::Out {
                        rack: saw_rack,
                        param: OutParam::Pan,
                    },
                },
            ),
            MidiMapping::new(
                5,
                MidiSource::Cc {
                    channel: Some(0),
                    cc: 23,
                },
                MidiValueMode::Absolute,
                MidiTarget::Param {
                    address: ParamRef::Out {
                        rack: RackRef::Master,
                        param: OutParam::Gain,
                    },
                },
            ),
            MidiMapping::new(
                6,
                MidiSource::PitchBend { channel: Some(0) },
                MidiValueMode::Absolute,
                MidiTarget::Param {
                    address: ParamRef::from_voice(saw_id, saw_res_param),
                },
            ),
        ],
        show_output_monitor: app.editor().workspace().monitor_visible(),
        ..app.config().clone()
    })
    .unwrap();
    app.set_config_persist_on_change(false);

    let lead = app
        .document()
        .project()
        .lanes
        .iter()
        .find(|lane| lane.rack == saw_id)
        .unwrap()
        .id;
    app.view(cadence_app::Cursor::Score(Some(lead), 0)).unwrap();
    assert_eq!(
        app.midi_surface()
            .focused_macro_targets()
            .first()
            .map(|(_, address)| *address),
        Some(ParamRef::from_voice(saw_id, saw_cutoff_param)),
        "Focused Macro 1 must address the Saw cutoff"
    );

    // Arm MIDI Record while STOPPED: CC adjusts live param without creating a modulation lane.
    app.studio(cadence_app::StudioCommand::ToggleMidiRecord)
        .unwrap();
    assert!(app.midi().recording());
    let mods_initial = app.document().project().modulations.len();
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 74,
        value: 64,
    })
    .unwrap();
    assert_eq!(
        app.document().project().modulations.len(),
        mods_initial,
        "stopped CC moves must not create automation lanes"
    );

    // Start playback!
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();

    // 1. Record FocusedMacro 0 (Saw Cutoff) across steps 0, 4, 8 -> single lazy Values pattern + Modulation!
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 74,
        value: 25,
    })
    .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 5 }).unwrap(); // transport.step = 4
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 74,
        value: 95,
    })
    .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 4 }).unwrap(); // transport.step = 8
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 74,
        value: 127,
    })
    .unwrap();

    let cutoff_target = ParamRef::from_voice(saw_id, saw_cutoff_param);
    let cutoff_mod = app
        .document()
        .project()
        .modulations
        .iter()
        .find(|m| m.target == cutoff_target)
        .expect("lazy Rack Filter Cutoff modulation created");
    let NodeBody::Values {
        unit,
        period,
        mode,
        points,
    } = &app.document().project().node(cutoff_mod.node).unwrap().body
    else {
        panic!("expected Values node");
    };
    assert_eq!(*unit, ValueUnit::Normalized);
    assert_eq!(*mode, ValueMode::Ramp);
    assert_eq!(*period, app.document().project().arrangement_steps() as u32);
    assert_eq!(points.len(), 3);
    assert_eq!(points[0].step, 0);
    assert_eq!(points[1].step, 4);
    assert_eq!(points[2].step, 8);
    assert!((points[2].value - 1.0).abs() < 1e-4);
    // Compiled audio score must contain the live updated ModLane!
    assert!(app
        .playback()
        .audio_score()
        .mod_lanes
        .iter()
        .any(|l| { l.target == saw_cutoff_param && (l.values[8] - 1.0).abs() < 1e-3 }));

    // Undo once: coalesced CC pass reverts atomically (removes lazy node + modulation)!
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(
        !app.document()
            .project()
            .modulations
            .iter()
            .any(|m| m.target == cutoff_target),
        "single atomic undo must revert the coalesced CC pass"
    );

    // 2. Effect parameter CC recording (Delay Feedback).
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 20,
        value: 100,
    })
    .unwrap();
    assert!(app.document().project().modulations.iter().any(|m| {
        m.target
            == ParamRef::Effect {
                device: delay_dev_id,
                param: EffectParam::Feedback,
            }
    }));

    // 3. LaneGain (Bass OutGain) preserves base out.gain trim + lazy OutGain automation; Undo removes automation!
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 21,
        value: 64,
    })
    .unwrap();
    assert!(
        (app.document()
            .project()
            .rack(bass_rack_id)
            .unwrap()
            .out()
            .gain()
            - orig_bass_gain)
            .abs()
            < 1e-6
    );
    assert!(app.document().project().modulations.iter().any(|m| {
        m.target
            == ParamRef::Out {
                rack: bass_rack,
                param: OutParam::Gain,
            }
    }));
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(
        (app.document()
            .project()
            .rack(bass_rack_id)
            .unwrap()
            .out()
            .gain()
            - orig_bass_gain)
            .abs()
            < 1e-6,
        "undoing lazy OutGain recording must preserve original out strip trim"
    );
    assert!(!app.document().project().modulations.iter().any(|m| {
        m.target
            == ParamRef::Out {
                rack: bass_rack,
                param: OutParam::Gain,
            }
    }));

    // 4. MasterGain CC recording.
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 23,
        value: 102,
    })
    .unwrap();
    assert!(app.document().project().modulations.iter().any(|m| {
        m.target
            == ParamRef::Out {
                rack: RackRef::Master,
                param: OutParam::Gain,
            }
    }));

    // 5. PitchBend mapped to Rack Filter Resonance records cleanly.
    app.hardware(MidiMessage::PitchBend {
        channel: 0,
        value: 4096,
    })
    .unwrap();
    assert!(app
        .document()
        .project()
        .modulations
        .iter()
        .any(|m| m.target == ParamRef::from_voice(saw_id, saw_res_param)));

    // 6. OutPan CC recording + Chrome & MIDI Deck view indicators!
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 22,
        value: 0, // hard left
    })
    .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 4 }).unwrap();
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 22,
        value: 127, // hard right
    })
    .unwrap();
    let pan_mod = app
        .document()
        .project()
        .modulations
        .iter()
        .find(|m| {
            m.target
                == ParamRef::Out {
                    rack: saw_rack,
                    param: OutParam::Pan,
                }
        })
        .expect("lazy OutPan modulation created");
    let NodeBody::Values { points, .. } =
        &app.document().project().node(pan_mod.node).unwrap().body
    else {
        panic!("expected Values node");
    };
    assert_eq!(points.len(), 2);
    assert!(points[0].value < 0.01);
    assert!(points[1].value > 0.99);

    // Chrome and MIDI Deck expose REC + last recorded CC target ("Saw · Pan")!
    app.studio(StudioCommand::GoDevices(DevicesTab::Midi))
        .unwrap();
    let fv = frame(&app);
    assert!(fv.chrome.midi_recording);
    assert_eq!(
        fv.chrome.midi_cc_last_recorded.as_deref(),
        Some("Saw · Pan")
    );
    let midi_view = fv
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Midi(m) => Some(m),
            _ => None,
        })
        .expect("MidiDeckView");
    assert!(midi_view.recording);
    assert_eq!(midi_view.cc_last_recorded.as_deref(), Some("Saw · Pan"));
}

#[test]
fn channel_pan_modulation_audibly_shifts_stereo_left_to_right_and_projects_to_mixer_and_graph() {
    let mut project = Project::demo();
    // Mute Echo send so stereo measurement isolates Saw's direct out pan cleanly.
    if let Some(music) = project.rack_mut(4) {
        music.clear_sends();
    }
    let saw_rack = RackRef::Rack(1);
    let node_id = project.max_id() + 1;
    let mod_id = node_id + 1;
    project.nodes.push(Node::named(
        node_id,
        "Lead Pan Sweep",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 64,
            mode: ValueMode::Ramp,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.0, // hard Left (-1.0)
                },
                ValuePoint {
                    step: 16,
                    value: 0.0, // hold hard Left through bar 1
                },
                ValuePoint {
                    step: 32,
                    value: 1.0, // hard Right (+1.0)
                },
                ValuePoint {
                    step: 63,
                    value: 1.0, // hold hard Right through bar 4
                },
            ],
        },
    ));
    project.modulations.push(Modulation {
        id: mod_id,
        name: "Lead Auto Pan".into(),
        target: ParamRef::Out {
            rack: saw_rack,
            param: OutParam::Pan,
        },
        node: node_id,
    });

    // 1. Validate rejects missing rack IDs on OutPan.
    let mut bad = project.clone();
    bad.modulations.last_mut().unwrap().target = ParamRef::Out {
        rack: RackRef::Rack(9999),
        param: OutParam::Pan,
    };
    assert!(bad.validate().is_err());

    // 2. Compile produces MixerAutomation targeting OutParam::Pan with 0..1 points.
    let score = project.compile().unwrap();
    let pan_auto = score
        .mixer
        .automations
        .iter()
        .find(|a| {
            a.target
                == MixerParamTarget::Out {
                    rack: saw_rack,
                    param: OutParam::Pan,
                }
        })
        .expect("compiled OutPan MixerAutomation");
    assert!(pan_auto.points[0].value < 0.01);
    assert!(pan_auto.points[32].value > 0.99);

    // 3. Real 24 kHz audio render verifies L-dominant energy in bar 1 and R-dominant energy in bar 3-4!
    let (rep, pcm) = render_schedule_pcm(&[(0, &score)], 0, 64, Vec::new(), 24_000).unwrap();
    assert_eq!(rep.output.full_scale_samples, 0);
    let (early_l, early_r) = slice_rms_lr(&pcm, 0.02, 0.24);
    let (late_l, late_r) = slice_rms_lr(&pcm, 0.55, 0.95);
    assert!(
        early_l > 0.02 && early_l > early_r * 2.5,
        "bar 1 must pan hard Left (L={early_l}, R={early_r})"
    );
    assert!(
        late_r > 0.02 && late_r > late_l * 2.5,
        "bars 3-4 must pan hard Right (L={late_l}, R={late_r})"
    );

    // 4. MixerDeckView projects live effective_pan + pan_modulators, and GraphDeckView wires the edge!
    let mut app = App::new_in_memory(project, PathBuf::from("pan_test.json")).unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
    let snap_left = AudioSnapshot {
        playing: true,
        absolute_step: 4,
        sample_rate: 48_000,
        ..AudioSnapshot::default()
    };
    let fv_l = app.frame_view(&snap_left, "test");
    let mix_l = fv_l
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Mixer(m) => Some(m),
            _ => None,
        })
        .unwrap();
    let ch_l = mix_l.racks.iter().find(|r| r.rack == saw_rack).unwrap();
    assert_eq!(ch_l.pan_modulators, vec!["Lead Pan Sweep".to_string()]);
    assert!(ch_l.effective_pan.unwrap() < -0.95);

    let snap_right = AudioSnapshot {
        playing: true,
        absolute_step: 40,
        sample_rate: 48_000,
        ..AudioSnapshot::default()
    };
    let fv_r = app.frame_view(&snap_right, "test");
    let mix_r = fv_r
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Mixer(m) => Some(m),
            _ => None,
        })
        .unwrap();
    let ch_r = mix_r.racks.iter().find(|r| r.rack == saw_rack).unwrap();
    assert!(ch_r.effective_pan.unwrap() > 0.95);

    // Graph deck connects Lead Pan Sweep node -> Saw Rack via Modulation edge!
    app.studio(StudioCommand::GoDeck(DeckKind::Graph)).unwrap();
    let fv_g = app.frame_view(&snap_right, "test");
    let graph = fv_g
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Graph(g) => Some(g),
            _ => None,
        })
        .unwrap();
    let node_pos = graph
        .columns
        .iter()
        .flat_map(|c| &c.nodes)
        .find(|n| n.target == GraphTarget::Node(node_id))
        .map(|n| (n.col, n.row))
        .expect("pan value node");
    let rack_pos = graph
        .columns
        .iter()
        .flat_map(|c| &c.nodes)
        .find(|n| n.target == GraphTarget::Rack(saw_rack))
        .map(|n| (n.col, n.row))
        .expect("saw rack node");
    assert!(
        graph.edges.iter().any(|e| {
            e.kind == GraphEdgeKind::Modulation
                && (e.from_col, e.from_row) == node_pos
                && (e.to_col, e.to_row) == rack_pos
        }),
        "Graph must wire OutPan modulation node -> Rack"
    );
}

#[test]
fn midi_learn_automatable_parity_and_sampler_smart_macros() {
    let mut app = App::new_in_memory(Project::demo(), "unused.json".into()).unwrap();
    app.author(cadence_app::RackOp::CreateRack {
        name: "SampMacro".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Sampler)),
    })
    .unwrap();
    let samp_id = app
        .document()
        .project()
        .racks
        .iter()
        .find(|r| r.name == "SampMacro")
        .unwrap()
        .id;

    // 1. Default Sampler Rack 8-knob Smart Macro bank maps continuous automatable params.
    let mut samp_app = App::new_in_memory(Project::empty(), "unused.json".into()).unwrap();
    samp_app
        .author(cadence_app::RackOp::CreateRack {
            name: "SampMacro".into(),
            role: RackRole::Voice,
            sound: Some(SoundChoice::Template(RackTemplate::Sampler)),
        })
        .unwrap();
    let samp_only_id = samp_app
        .editor()
        .workspace()
        .selection()
        .voice_rack(samp_app.document().project())
        .unwrap();
    samp_app
        .studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    let surface = samp_app.midi_surface();
    let targets = surface.focused_macro_targets();
    let expected = [
        (2u16, ModuleParam::Cutoff),
        (2, ModuleParam::Resonance),
        (4, ModuleParam::Attack),
        (4, ModuleParam::Decay),
        (4, ModuleParam::Sustain),
        (4, ModuleParam::Release),
        (5, ModuleParam::Pan),
        (1, ModuleParam::Fine),
    ];
    assert_eq!(targets.len(), 8);
    for ((_, addr), (exp_mod, exp_param)) in targets.iter().zip(expected) {
        assert_eq!(
            *addr,
            ParamRef::Module {
                rack: samp_only_id,
                zone: 1,
                module: exp_mod,
                param: exp_param,
            }
        );
        assert!(addr.is_automatable());
    }

    // 2. MIDI Learn rejects non-automatable controls on Rack Deck (e.g. Sampler LoopMode).
    app.studio(StudioCommand::OpenRack(RackRef::Rack(samp_id)))
        .unwrap();
    app.view(cadence_app::Cursor::Panel(1)).unwrap();
    let loop_row = app
        .controls()
        .rows()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::Param(ParamRef::Module {
                    param: ModuleParam::LoopMode,
                    ..
                })
            )
        })
        .expect("LoopMode row on Sampler module faceplate");
    app.view(cadence_app::Cursor::Control(loop_row)).unwrap();
    assert!(
        app.midi_surface().learn_target_from_focus().is_none(),
        "MIDI Learn must reject non-automatable ModuleParam::LoopMode"
    );

    // Step back to Quick pins pill (slot 0) where Cutoff lives.
    app.view(cadence_app::Cursor::Panel(0)).unwrap();
    let cutoff_row = app
        .controls()
        .rows()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::Param(ParamRef::Module {
                    param: ModuleParam::Cutoff,
                    ..
                })
            )
        })
        .expect("Cutoff row on Quick panel");
    app.view(cadence_app::Cursor::Control(cutoff_row)).unwrap();
    assert!(app.midi_surface().learn_target_from_focus().is_some());
}

#[test]
fn staged_release_all_stop_clears_staging_and_alt_enter_exits_empty() {
    let mut app = demo_app();
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();

    // Launch Lead override so we have an active override to release.
    let lead_lane = lane_id(&app, "Lead");
    let lead_entry = app.document().project().lane(lead_lane).unwrap().launch[1];
    app.live(cadence_app::LiveOp::Launch {
        lane: lead_lane,
        entry: lead_entry,
        at: None,
    })
    .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 17 })
        .unwrap();
    assert!(app.playback().performance().lane_state(lead_lane).is_some());

    // Enter staging -> `Action::ReleaseAll` stages a Release instead of releasing immediately.
    app.live(cadence_app::LiveOp::Stage).unwrap();
    assert!(app.playback().stage().changes().is_some());
    app.live(cadence_app::LiveOp::ReleaseAll { at: None })
        .unwrap();
    assert!(
        app.playback().performance().lane_state(lead_lane).is_some(),
        "release_all while staging must stage Release, not release immediately"
    );
    assert_eq!(app.playback().stage().changes().unwrap().len(), 1);

    // Full Action::Stop clears staging.
    app.live(cadence_app::LiveOp::Stop).unwrap();
    assert!(
        app.playback().stage().changes().is_none(),
        "Full Action::Stop must clear active staging"
    );

    // Alt-Enter aligns with `S`: entering empty staging then pressing Alt-Enter exits cleanly.
    app.press_keys(["Alt+Enter"]).unwrap();
    assert!(app.playback().stage().changes().is_some());
    app.press_keys(["Alt+Enter"]).unwrap();
    assert!(
        app.playback().stage().changes().is_none(),
        "Second Alt-Enter with empty staging exits cleanly just like S"
    );
}

#[test]
fn midi_cc_overdub_preserves_channel_strip_gain_trim() {
    let mut overdub_proj = Project::demo();
    let rack_id = overdub_proj.racks[0].id;
    let rack_ref = RackRef::Rack(rack_id);
    let node_id = overdub_proj.max_id() + 1;
    let mod_id = overdub_proj.max_id() + 2;
    overdub_proj.racks[0].set_out_gain(0.5).unwrap();
    overdub_proj.nodes.push(Node::named(
        node_id,
        "GainMod",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Ramp,
            points: vec![ValuePoint {
                step: 0,
                value: 0.8,
            }],
        },
    ));
    overdub_proj.modulations.push(Modulation {
        id: mod_id,
        name: "Rack0 Gain".into(),
        node: node_id,
        target: ParamRef::Out {
            rack: rack_ref,
            param: OutParam::Gain,
        },
    });
    let mut overdub_app = App::new_in_memory(overdub_proj, "overdub.json".into()).unwrap();
    let mut fixture = overdub_app.config().clone();
    fixture.show_output_monitor = overdub_app.editor().workspace().monitor_visible();
    fixture.midi_mappings.push(MidiMapping {
        id: 99,
        label: "Rack0 Gain".into(),
        source: MidiSource::Cc {
            channel: None,
            cc: 74,
        },
        mode: MidiValueMode::Absolute,
        target: MidiTarget::Param {
            address: ParamRef::Out {
                rack: rack_ref,
                param: OutParam::Gain,
            },
        },
        min: 0.0,
        max: 1.0,
        invert: false,
        pickup: false,
    });
    overdub_app.apply_config(fixture).unwrap();
    overdub_app.set_config_persist_on_change(false);
    overdub_app
        .live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    overdub_app
        .studio(cadence_app::StudioCommand::ToggleMidiRecord)
        .unwrap();
    let _ = overdub_app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 74,
        value: 96,
    });
    assert!(
        (overdub_app
            .document()
            .project()
            .rack(rack_id)
            .unwrap()
            .out()
            .gain()
            - 0.5)
            .abs()
            < 1e-4,
        "CC-overdubbing a multiplicative OutGain modulation must preserve base out.gain trim"
    );
}

#[test]
fn midi_pad_mutes_reflect_staged_state_profile_validation_and_config_persistence() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut app = App::new_with_host_io(
        Project::demo(),
        "/virtual/midi.json".into(),
        Arc::clone(&io) as Arc<dyn HostIo>,
    )
    .unwrap();

    // 1. MIDI pad Mutes LEDs reflect staged mute state.
    app.apply_config(cadence_core::config::UserConfig {
        midi_pad_mode: MidiPadMode::Mutes,
        midi_profile: "arturia_minilab3".into(),
        show_output_monitor: app.editor().workspace().monitor_visible(),
        ..app.config().clone()
    })
    .unwrap();
    app.set_config_persist_on_change(false);
    app.live(cadence_app::LiveOp::Stage).unwrap();
    let lane0 = app.document().project().lanes[0].id;
    app.live(cadence_app::LiveOp::set_lane_muted(lane0, true))
        .unwrap();
    let pads = app.midi_surface().compute_pad_states();
    assert_eq!(
        pads[0].1,
        (127, 16, 16),
        "MIDI pad Mutes LED must turn muted red when lane mute is staged"
    );
    assert!(!pads[0].2);
    app.live(cadence_app::LiveOp::Stop).unwrap();

    // 2. `Action::SetMidiProfile` rejects unknown profile names.
    assert!(
        app.hardware(cadence_app::HardwareOp::SetMidiProfile {
            profile: "nonexistent_hardware_9000".into(),
        })
        .is_err(),
        "SetMidiProfile must validate profile names"
    );

    // 3. `Action::SetMidiPadMode` & `Action::SetMidiPickup` persist config via `HostIo`.
    app.apply_config(cadence_core::config::UserConfig::default())
        .unwrap();
    app.hardware(cadence_app::HardwareOp::SetMidiPadMode {
        mode: MidiPadMode::Sections,
    })
    .unwrap();
    assert_eq!(
        io.saved_config().unwrap().midi_pad_mode,
        MidiPadMode::Sections
    );
    app.hardware(cadence_app::HardwareOp::SetMidiPickup { enabled: false })
        .unwrap();
    assert!(!io.saved_config().unwrap().midi_pickup);
}

#[test]
fn midi_deck_device_profile_navigation_crud_confirm_and_persistence() {
    let dir = tempfile::tempdir().unwrap();
    let io = Arc::new(MemoryHostIo::new(dir.path()));
    let mut app = App::new_with_host_io(
        Project::demo(),
        dir.path().join("midi_deck.json"),
        Arc::clone(&io) as Arc<dyn HostIo>,
    )
    .unwrap();
    app.apply_config(cadence_core::config::UserConfig {
        midi_profile: "standard_cc".into(),
        ..cadence_core::config::UserConfig::default()
    })
    .unwrap();
    assert!(app
        .observe_midi_ports(
            vec!["MiniLab 3 MIDI".into(), "Launchpad X".into()],
            vec!["MiniLab 3 MIDI".into()],
        )
        .is_empty());

    // Push Arrange onto trail then open Devices · MIDI Deck (`g e 4` -> `v e`).
    keys(&mut app, ["1", "g", "e", "4", "v", "e"]);
    assert!(app.editor().devices_focused());

    // 1. DEVICE & PROFILE vertical group (rows 0..5) above MAPPINGS (5..):
    //    bare `h`/`l` strictly no-op; pointer row selection targets rows across both groups.
    let mv0 = match &frame(&app)
        .decks
        .into_iter()
        .find(|d| matches!(d.view, DeckView::Midi(_)))
        .unwrap()
        .view
    {
        DeckView::Midi(m) => m.clone(),
        _ => unreachable!(),
    };
    assert_eq!(mv0.device_rows.len(), 5);
    assert_eq!(mv0.device_rows[0].label, "IN");
    assert_eq!(mv0.device_rows[1].label, "OUT");
    assert_eq!(mv0.device_rows[2].label, "Profile");
    assert_eq!(mv0.device_rows[3].label, "Pads");
    assert_eq!(mv0.device_rows[4].label, "Pickup");
    assert!(mv0.device_rows[0].selected);

    // Bare `h`/`l` is strictly a no-op on MIDI Deck.
    let pad_before = app.config().midi_pad_mode;
    let pickup_before = app.config().midi_pickup;
    keys(&mut app, ["h", "l"]);
    assert_eq!(app.midi().cursor(), 0);
    assert_eq!(app.config().midi_pad_mode, pad_before);
    assert_eq!(app.config().midi_pickup, pickup_before);

    // Pointer row selection selects across DEVICE & PROFILE (0..5) and MAPPINGS (5..).
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectDevicesRow {
        row: 5,
        activate: false,
    })
    .unwrap();
    assert_eq!(app.midi().cursor(), 5);
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectDevicesRow {
        row: 0,
        activate: false,
    })
    .unwrap();
    assert_eq!(app.midi().cursor(), 0);

    // 2. Global `t` (Transport pie), `i` (no-op), and `Backspace` (back trail / unzoom).
    let in_before = app.config().midi_in_port.clone();
    keys(&mut app, ["i"]);
    assert_eq!(
        app.config().midi_in_port,
        in_before,
        "`i` must not hijack MIDI IN port on Devices · MIDI"
    );
    keys(&mut app, ["t"]);
    assert_eq!(
        app.bindings().mode_name(),
        "TRANSPORT",
        "`t` must open global Transport Pie on Devices · MIDI"
    );
    keys(&mut app, ["Esc"]);
    assert!(app.editor().devices_focused());
    // `Backspace` invokes global back (unzooms `zz`) instead of cycling Pads or deleting mappings.
    keys(&mut app, ["z", "z"]);
    assert!(app.editor().workspace().workspace_zoomed());
    keys(&mut app, ["Backspace"]);
    assert!(
        !app.editor().workspace().workspace_zoomed(),
        "`Backspace` must restore global back navigation (unzoom) on Devices · MIDI"
    );
    assert_eq!(app.config().midi_pad_mode, pad_before);
    assert!(app.editor().devices_focused());

    // 3. `Enter` / `e` opens pickers on DEVICE & PROFILE and toggles Pickup.
    keys(&mut app, ["Enter"]);
    assert_eq!(app.bindings().mode_name(), "PICK");
    keys(&mut app, ["Down", "Enter"]); // Choose "MiniLab 3 MIDI"
    assert_eq!(app.config().midi_in_port.as_deref(), Some("MiniLab 3 MIDI"));
    // Row 3 (Pads): picker chooses next pad mode; Row 4 (Pickup): `Enter` toggles pickup.
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectDevicesRow {
        row: 3,
        activate: true,
    })
    .unwrap();
    keys(&mut app, ["Down", "Enter"]);
    assert_ne!(app.config().midi_pad_mode, pad_before);
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectDevicesRow {
        row: 4,
        activate: true,
    })
    .unwrap();
    assert_ne!(app.config().midi_pickup, pickup_before);
    // `r` rescans MIDI ports cleanly.
    let rescan_out = app
        .key(cadence_app::KeyEvent::new(
            cadence_app::KeyCode::Char('r'),
            cadence_app::KeyModifiers::NONE,
        ))
        .unwrap();
    assert!(rescan_out.midi_rescan);

    // 4. `c` "Add MIDI Mapping..." picker covers Transport / Sections / Lanes / Smart & Project Macros
    //    and arms MIDI Learn so the next incoming CC creates a user mapping!
    keys(&mut app, ["c"]);
    assert_eq!(app.bindings().mode_name(), "PICK");
    let picker_labels: Vec<String> = match frame(&app).overlay {
        Some(cadence_app::view::OverlayView::Picker(pv)) => {
            pv.items.into_iter().map(|(label, _, _)| label).collect()
        }
        other => panic!("expected Add MIDI Mapping picker, got {other:?}"),
    };
    assert!(picker_labels.iter().any(|l| l.contains("Transport")));
    assert!(picker_labels.iter().any(|l| l.contains("Section")));
    assert!(picker_labels.iter().any(|l| l.contains("Lane")));
    assert!(picker_labels.iter().any(|l| l.contains("Smart Macro 1")));
    assert!(picker_labels.iter().any(|l| l.contains("Project Macro M1")));
    keys(&mut app, ["Enter"]); // Arm Learn on first target (Transport: Play / Pause)
    assert!(app.midi().learn_target().is_some());
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: 64,
        value: 127,
    })
    .unwrap();
    assert!(app.midi().learn_target().is_none());
    assert_eq!(app.config().midi_mappings.len(), 1);
    let user_id = app.config().midi_mappings[0].id;

    // 5. Select the user mapping (user mappings appear first at row 5), toggle invert (`w`),
    //    then verify Profile switch Confirm guard!
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectDevicesRow {
        row: 5,
        activate: false,
    })
    .unwrap();
    assert!(!app.config().midi_mappings[0].invert);
    keys(&mut app, ["w"]);
    assert!(
        app.config()
            .midi_mappings
            .iter()
            .find(|m| m.id == user_id)
            .unwrap()
            .invert,
        "`w` must toggle invert on selected user mapping"
    );

    // Switching built-in Profile while user mappings exist triggers Confirm overlay!
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectDevicesRow {
        row: 2,
        activate: true,
    })
    .unwrap();
    keys(&mut app, ["Down", "Enter"]);
    assert_eq!(
        app.bindings().mode_name(),
        "CONFIRM",
        "Switching built-in Profile with user mappings must open Confirm overlay"
    );
    keys(&mut app, ["Esc"]);
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(
        app.config().midi_mappings.len(),
        1,
        "Cancelling profile switch confirm must preserve user mappings"
    );

    // 6. Save custom `.midi.json` profile, persist `midi_profile_path` in UserConfig, and reload cleanly!
    let custom_path = dir.path().join("my-rig.midi.json");
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::SaveMidiProfile,
    ))
    .unwrap();
    let request = app.press_key("F").unwrap().file_dialog.unwrap();
    app.session(request.complete(Some(custom_path.clone())))
        .unwrap();
    app.press_key("Esc").unwrap();
    assert!(io.exists(&custom_path));
    assert_eq!(
        app.config().midi_profile_path.as_deref(),
        Some(custom_path.as_path()),
        "Saving custom profile must persist midi_profile_path in UserConfig"
    );
    let persisted_cfg = io.saved_config().expect("persisted UserConfig");
    assert_eq!(
        persisted_cfg.midi_profile_path.as_deref(),
        Some(custom_path.as_path())
    );
    // Clean round-trip via cadence-formats config codec + reload into fresh App via HostIo.
    let cfg_bytes = cadence_formats::config::write_user_config_json(&persisted_cfg).unwrap();
    let cfg_back = cadence_formats::config::parse_user_config_json(&cfg_bytes).unwrap();
    assert_eq!(cfg_back.midi_profile_path, persisted_cfg.midi_profile_path);
    let mut reloaded = App::new_with_host_io(
        Project::demo(),
        dir.path().join("reloaded.json"),
        Arc::clone(&io) as Arc<dyn HostIo>,
    )
    .unwrap();
    reloaded.apply_config(cfg_back).unwrap();
    assert_eq!(
        reloaded.config().midi_profile_path.as_deref(),
        Some(custom_path.as_path())
    );
    assert!(
        reloaded.midi_surface().profile().mappings.iter().any(|m| {
            matches!(
                m.source,
                MidiSource::Cc {
                    channel: Some(0),
                    cc: 64
                }
            )
        }),
        "apply_config must reload custom .midi.json mappings automatically"
    );

    // 7. `X` opens Confirm overlay to clear all user mappings; confirming clears them; `x` deletes individual user mapping.
    keys(&mut app, ["X"]);
    assert_eq!(app.bindings().mode_name(), "CONFIRM");
    keys(&mut app, ["y"]);
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert!(app.config().midi_mappings.is_empty());

    // Add a user mapping and delete it with `x`.
    let mut fixture = app.config().clone();
    fixture.show_output_monitor = app.editor().workspace().monitor_visible();
    fixture.midi_mappings.push(MidiMapping::new(
        777,
        MidiSource::Cc {
            channel: Some(0),
            cc: 91,
        },
        MidiValueMode::Absolute,
        MidiTarget::Param {
            address: ParamRef::Out {
                rack: RackRef::Master,
                param: OutParam::Gain,
            },
        },
    ));
    app.apply_config(fixture).unwrap();
    app.set_config_persist_on_change(false);
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectDevicesRow {
        row: 5,
        activate: false,
    })
    .unwrap();
    keys(&mut app, ["x"]);
    assert!(
        app.config().midi_mappings.is_empty(),
        "`x` must delete the focused user mapping"
    );

    // 8. Built-in `standard_cc` routes Master Gain strictly through `ParamRef::Out { Master, Gain }`.
    let std_profile = cadence_core::midi_map::MidiProfile::standard_cc();
    let master_cc = std_profile
        .mappings
        .iter()
        .find(|m| {
            matches!(
                m.target,
                MidiTarget::Param {
                    address: ParamRef::Out {
                        rack: RackRef::Master,
                        param: OutParam::Gain,
                    }
                }
            )
        })
        .expect("standard_cc must bind Master Gain via ParamRef::Out { Master, Gain }");
    let MidiSource::Cc { cc, .. } = master_cc.source else {
        panic!("expected CC source for Master Gain");
    };
    app.apply_config(cadence_core::config::UserConfig {
        midi_profile: "standard_cc".into(),
        midi_pickup: false,
        ..cadence_core::config::UserConfig::default()
    })
    .unwrap();
    let before_master = app.document().project().master.out().gain();
    app.hardware(MidiMessage::Control {
        channel: 0,
        controller: cc,
        value: 64,
    })
    .unwrap();
    let after_master = app.document().project().master.out().gain();
    assert!(
        (after_master - before_master).abs() > 0.1 && after_master > 0.05 && after_master < before_master,
        "standard_cc Master Gain CC=64 must lower Master out gain cleanly (before={before_master}, after={after_master})"
    );
}
