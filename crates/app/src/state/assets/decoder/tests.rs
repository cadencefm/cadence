use super::*;
use crate::browser::BrowserTarget;
use crate::{App, Project};
use cadence_core::sampler::SampleLibrary;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

fn fixture() -> (tempfile::TempDir, App) {
    let folder = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(folder.path()).unwrap();
    let path = root.join("tone.wav");
    let mut wave = hound::WavWriter::create(
        &path,
        hound::WavSpec {
            channels: 1,
            sample_rate: 8_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for _ in 0..80 {
        wave.write_sample(1_000_i16).unwrap();
    }
    wave.finalize().unwrap();
    let project = root.join("project.json");
    let library = SampleLibrary::from_roots_only(std::slice::from_ref(&root), Some(&project));
    let io = Arc::new(crate::host_io::MemoryHostIo::new(&root));
    io.insert_file(&path, std::fs::read(&path).unwrap());
    let app = App::with_host_io(
        Project::empty(),
        cadence_core::mixer::LiveFlags::default(),
        project,
        library,
        io,
    )
    .unwrap();
    (folder, app)
}

fn settle(app: &mut App) {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let out = app.poll_browser_updates().unwrap();
        assert!(
            out.audition
                .as_ref()
                .and_then(|a| a.sample_preview())
                .is_none(),
            "failed intent must not resume"
        );
        if !app.browser_busy() {
            return;
        }
        assert!(Instant::now() < deadline, "browser worker did not settle");
        thread::sleep(Duration::from_millis(2));
    }
}

fn assert_failed_without_edit(app: &App, text: &str) {
    assert!(app.is_sample_browser());
    assert!(!app.browser_busy());
    assert!(!app.browser_accept_pending());
    assert!(!app.has_pending_or_active_audition());
    let view = app.browser_view().unwrap();
    assert!(view.sample.is_none());
    assert!(view
        .error
        .as_ref()
        .is_some_and(|error| error.contains(text)));
    assert_eq!(app.revision(), 0);
    assert!(app.project().racks.is_empty());
}

#[test]
fn decoder_panic_clears_pending_intents_and_worker_can_load_next_request() {
    let (_folder, mut app) = fixture();
    let panic_once = AtomicBool::new(true);
    app.assets_mut().decoder.worker = Some(
        BrowserLoader::with_decoder(move |job| {
            assert!(
                !panic_once.swap(false, Ordering::Relaxed),
                "injected decoder panic"
            );
            cadence_core::sampler::load_sample_file(&job.path, Some(job.label.clone()))
                .map_err(|error| format!("{error:#}"))
        })
        .unwrap(),
    );
    app.begin_sample_browser(BrowserTarget::NewSampler).unwrap();
    app.press_keys(["A", "Enter"]).unwrap();
    settle(&mut app);
    assert_failed_without_edit(&app, "failed unexpectedly");
    app.press_keys(["r"]).unwrap();
    settle(&mut app);
    assert!(app.browser_view().unwrap().sample.is_some());
    assert!(app.browser_view().unwrap().error.is_none());
    assert_eq!(app.revision(), 0);
}

#[test]
fn disconnected_submitted_worker_clears_acceptance_and_retry_recreates_worker() {
    let (_folder, mut app) = fixture();
    let (tx, jobs) = mpsc::sync_channel(1);
    let (results, rx) = mpsc::sync_channel(1);
    app.assets_mut().decoder.worker = Some(BrowserLoader {
        tx,
        rx,
        active: Arc::new(AtomicU64::new(0)),
    });
    app.begin_sample_browser(BrowserTarget::NewSampler).unwrap();
    app.press_keys(["A", "Enter"]).unwrap();
    assert!(matches!(
        app.assets().decoder.selection,
        Selection::Decoding {
            submitted: true,
            ..
        }
    ));
    drop(jobs);
    drop(results);
    app.poll_browser_updates().unwrap();
    assert_failed_without_edit(&app, "disconnected");
    assert!(app.assets().decoder.worker.is_none());
    app.press_keys(["r"]).unwrap();
    settle(&mut app);
    assert!(app.browser_view().unwrap().sample.is_some());
    assert!(app.browser_view().unwrap().error.is_none());
}

#[test]
fn disconnected_enqueue_recovers_when_browser_reopens() {
    let (_folder, mut app) = fixture();
    let (tx, jobs) = mpsc::sync_channel(1);
    let (results, rx) = mpsc::sync_channel(1);
    drop(jobs);
    drop(results);
    app.assets_mut().decoder.worker = Some(BrowserLoader {
        tx,
        rx,
        active: Arc::new(AtomicU64::new(0)),
    });
    app.begin_sample_browser(BrowserTarget::NewSampler).unwrap();
    assert_failed_without_edit(&app, "disconnected");
    app.press_keys(["Esc", "Ctrl+b"]).unwrap();
    settle(&mut app);
    assert!(app.browser_view().unwrap().sample.is_some());
    assert!(app.browser_view().unwrap().error.is_none());
}

#[test]
fn late_decode_cannot_satisfy_another_request_for_the_same_path() {
    let (_folder, mut app) = fixture();
    let (tx, jobs) = mpsc::sync_channel(1);
    let (results, rx) = mpsc::sync_channel(1);
    app.assets_mut().decoder.worker = Some(BrowserLoader {
        tx,
        rx,
        active: Arc::new(AtomicU64::new(0)),
    });
    app.begin_sample_browser(BrowserTarget::NewSampler).unwrap();
    let obsolete = jobs.try_recv().unwrap();
    app.press_keys(["Enter", "Esc", "Ctrl+b"]).unwrap();
    let current = jobs.try_recv().unwrap();
    assert_eq!(obsolete.path, current.path);
    assert_ne!(obsolete.token, current.token);
    app.press_keys(["A"]).unwrap();
    let sample = app.io().load_sample_file(&current.path, None).unwrap();
    results
        .send(BrowserResult {
            job: obsolete,
            result: Ok(Arc::clone(&sample)),
        })
        .unwrap();
    assert!(app.poll_browser_updates().unwrap().audition.is_none());
    assert!(app.browser_busy());
    assert!(app.assets().prepared_sample().is_none());
    app.press_keys(["/", "t", "Enter"]).unwrap();
    results
        .send(BrowserResult {
            job: current,
            result: Ok(sample),
        })
        .unwrap();
    assert!(app.poll_browser_updates().unwrap().audition.is_none());
    assert!(app.assets().prepared_sample().is_some());
    assert!(!app.has_pending_or_active_audition());
    assert!(!app.dirty());
}

#[test]
fn a_query_change_rejects_the_old_sample_hit_even_if_the_file_still_matches() {
    use crate::pointer::SheetOp;
    let (_folder, mut app) = fixture();
    app.begin_sample_browser(BrowserTarget::NewSampler).unwrap();
    settle(&mut app);
    let hit = app
        .overlay_stamp()
        .unwrap()
        .respond(SheetOp::ActivateRow(0));
    app.press_keys(["/", "t"]).unwrap();
    let view = app.browser_view().unwrap();
    assert_eq!(view.query, "t");
    assert_eq!(view.filtered, 1);
    app.apply_pointer_op(hit).unwrap();
    assert!(app.is_sample_browser());
    assert!(!app.browser_accept_pending());
    assert!(app.project().racks.is_empty());
}

fn choose_sampler(app: &mut App, path: &str, template: &str) {
    use crate::{KeyStep, WorkflowKind};
    use cadence_core::{
        presets::{PresetCatalog, PresetEntry},
        rack::RackPatch,
    };
    let zone = cadence_core::rack::RackZone::sample_pad(1, "Hit", 60, path);
    let mut patch = RackPatch::default_sampler();
    patch.panel_pins.clear();
    patch.zones = vec![zone];
    if template == "m" {
        patch.zones.push(cadence_core::rack::RackZone::sample_pad(
            2, "Layer", 60, path,
        ));
    }
    if template == "d" {
        patch.zones.push(cadence_core::rack::RackZone::sample_pad(
            2,
            "Other",
            84,
            "./other.wav",
        ));
        patch.kit_name = "Tuned".into();
    }
    let entry = PresetEntry {
        id: "pulse".into(),
        name: "Tuned".into(),
        category: Some(if template == "d" { "Kit" } else { "Sampler" }.into()),
        path: app.doc().asset_base().join("pulse.json"),
        patch,
    };
    app.set_preset_catalog(PresetCatalog::from_entries(vec![], vec![entry], vec![]));
    app.begin_workflow(WorkflowKind::Rack).unwrap();
    app.press_keys([KeyStep::text("Sound")]).unwrap();
    app.press_keys(["Enter", template, "/"]).unwrap();
    app.press_keys([KeyStep::text("Tuned")]).unwrap();
    app.press_keys(["Tab", "A"]).unwrap();
}

#[test]
fn the_rack_chooser_prepares_its_media_without_installing_a_project_rack() {
    for template in ["s", "m", "d"] {
        let (_folder, mut app) = fixture();
        choose_sampler(&mut app, "./tone.wav", template);
        assert!(app.browser_busy(), "{template}: {}", app.status());
        let deadline = Instant::now() + Duration::from_secs(3);
        let out = loop {
            let out = app.poll_browser_updates().unwrap();
            if !app.browser_busy() {
                break out;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(2));
        };
        let Some(crate::AuditionCommand::Rack { samples, .. }) = out.audition else {
            panic!("{template}: {}", app.status())
        };
        if template == "m" {
            assert_eq!(samples.len(), 2);
            assert!(Arc::ptr_eq(&samples[0].1, &samples[1].1));
        } else {
            assert_eq!(samples.len(), 1);
        }
        assert_eq!(samples[0].1.frames, 80);
        assert!(app.sample_bank().is_empty());
        assert!(app.project().racks.is_empty());
        assert!(!app.dirty());
        let stop = app.press_keys(["A"]).unwrap().pop().unwrap();
        assert!(matches!(stop.audition, Some(crate::AuditionCommand::Stop)));
    }
}

#[test]
fn a_missing_preset_sample_names_the_file_and_never_arms_a_voice() {
    let (_folder, mut app) = fixture();
    choose_sampler(&mut app, "./absent.wav", "s");
    assert!(!app.has_pending_or_active_audition());
    assert!(!app.browser_busy());
    assert!(app.status().contains("absent.wav"), "{}", app.status());
    assert!(!app.dirty());
}

#[test]
fn leaving_the_preset_selection_retires_a_late_sample() {
    for key in ["Esc", "A", "Enter", "reload", "stop"] {
        let (_folder, mut app) = fixture();
        let (tx, jobs) = mpsc::sync_channel(1);
        let (results, rx) = mpsc::sync_channel(1);
        app.assets_mut().decoder.worker = Some(BrowserLoader {
            tx,
            rx,
            active: Arc::new(AtomicU64::new(0)),
        });
        choose_sampler(&mut app, "./tone.wav", "s");
        assert!(app.has_pending_or_active_audition());
        let obsolete = jobs.try_recv().unwrap();
        let sample = app.io().load_sample_file(&obsolete.path, None).unwrap();
        match key {
            "reload" => app.reload_presets(),
            "stop" => {
                app.apply(crate::Action::StopAudition).unwrap();
            }
            _ => {
                app.press_keys([key]).unwrap();
            }
        }
        results
            .send(BrowserResult {
                job: obsolete,
                result: Ok(sample),
            })
            .unwrap();
        assert!(
            app.poll_browser_updates().unwrap().audition.is_none(),
            "{key}"
        );
        assert!(!app.browser_busy());
        assert!(!app.has_pending_or_active_audition());
        assert!(!app.dirty());
    }
}
