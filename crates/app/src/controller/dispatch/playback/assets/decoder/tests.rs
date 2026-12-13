use super::*;
use crate::{App, Project};
use cadence_core::sampler::SampleLibrary;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

fn fixture(worker: Option<BrowserLoader>) -> (tempfile::TempDir, App) {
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
    let preferences = crate::preferences::Preferences::default();
    let catalogs = super::super::PresetSearch::Directories(&[]).discover(
        io.as_ref(),
        &project,
        &root,
        preferences.get(),
        None,
    );
    let mut assets = AssetCatalogs::new(
        library,
        catalogs,
        Vec::new(),
        crate::SampleRoots::Configured(Vec::new()),
    );
    assets.decoder.worker = worker;
    let app = App::with_assets(
        Project::empty(),
        cadence_core::mixer::LiveFlags::default(),
        crate::DocumentPath::Opened(project),
        assets,
        io,
        preferences,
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
    assert!(app
        .projection(&Default::default())
        .sample_browser()
        .is_some());
    assert!(!app.browser_busy());
    assert!(!app.browser_accept_pending());
    assert!(!app.has_pending_or_active_audition());
    let view = app
        .projection(&Default::default())
        .sample_browser()
        .unwrap();
    assert!(view.sample.is_none());
    assert!(view
        .error
        .as_ref()
        .is_some_and(|error| error.contains(text)));
    assert_eq!(app.document().revision(), 0);
    assert!(app.document().project().racks.is_empty());
}

#[test]
fn decoder_panic_clears_pending_intents_and_worker_can_load_next_request() {
    let panic_once = AtomicBool::new(true);
    let (_folder, mut app) = fixture(Some(
        BrowserLoader::with_decoder(move |job| {
            assert!(
                !panic_once.swap(false, Ordering::Relaxed),
                "injected decoder panic"
            );
            cadence_core::sampler::load_sample_file(&job.path, Some(job.label.clone()))
                .map_err(|error| format!("{error:#}"))
        })
        .unwrap(),
    ));
    app.studio(crate::StudioCommand::BrowseSamples).unwrap();
    app.press_keys(["A", "Enter"]).unwrap();
    settle(&mut app);
    assert_failed_without_edit(&app, "failed unexpectedly");
    app.press_keys(["r"]).unwrap();
    settle(&mut app);
    assert!(app
        .projection(&Default::default())
        .sample_browser()
        .unwrap()
        .sample
        .is_some());
    assert!(app
        .projection(&Default::default())
        .sample_browser()
        .unwrap()
        .error
        .is_none());
    assert_eq!(app.document().revision(), 0);
}

#[test]
fn disconnected_submitted_worker_clears_acceptance_and_retry_recreates_worker() {
    let (tx, jobs) = mpsc::sync_channel(1);
    let (results, rx) = mpsc::sync_channel(1);
    let (_folder, mut app) = fixture(Some(BrowserLoader {
        tx,
        rx,
        active: Arc::new(AtomicU64::new(0)),
    }));
    app.studio(crate::StudioCommand::BrowseSamples).unwrap();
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
    assert!(app
        .projection(&Default::default())
        .sample_browser()
        .unwrap()
        .sample
        .is_some());
    assert!(app
        .projection(&Default::default())
        .sample_browser()
        .unwrap()
        .error
        .is_none());
}

#[test]
fn disconnected_enqueue_recovers_when_browser_reopens() {
    let (tx, jobs) = mpsc::sync_channel(1);
    let (results, rx) = mpsc::sync_channel(1);
    drop(jobs);
    drop(results);
    let (_folder, mut app) = fixture(Some(BrowserLoader {
        tx,
        rx,
        active: Arc::new(AtomicU64::new(0)),
    }));
    app.studio(crate::StudioCommand::BrowseSamples).unwrap();
    assert_failed_without_edit(&app, "disconnected");
    app.press_keys(["Esc", "Ctrl+b"]).unwrap();
    settle(&mut app);
    assert!(app
        .projection(&Default::default())
        .sample_browser()
        .unwrap()
        .sample
        .is_some());
    assert!(app
        .projection(&Default::default())
        .sample_browser()
        .unwrap()
        .error
        .is_none());
}

#[test]
fn late_decode_cannot_satisfy_another_request_for_the_same_path() {
    let (tx, jobs) = mpsc::sync_channel(1);
    let (results, rx) = mpsc::sync_channel(1);
    let (_folder, mut app) = fixture(Some(BrowserLoader {
        tx,
        rx,
        active: Arc::new(AtomicU64::new(0)),
    }));
    app.studio(crate::StudioCommand::BrowseSamples).unwrap();
    let obsolete = jobs.try_recv().unwrap();
    app.press_keys(["Enter", "Esc", "Ctrl+b"]).unwrap();
    let current = jobs.try_recv().unwrap();
    assert_eq!(obsolete.path, current.path);
    assert_ne!(obsolete.token, current.token);
    app.press_keys(["A"]).unwrap();
    let sample = cadence_core::sampler::load_sample_file(&current.path, None).unwrap();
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
    assert!(!app.document().dirty());
}

#[test]
fn a_query_change_rejects_the_old_sample_hit_even_if_the_file_still_matches() {
    use crate::pointer::SheetOp;
    let (_folder, mut app) = fixture(None);
    app.studio(crate::StudioCommand::BrowseSamples).unwrap();
    settle(&mut app);
    let hit = app
        .overlay_stamp()
        .unwrap()
        .respond(SheetOp::ActivateRow(0));
    app.press_keys(["/", "t"]).unwrap();
    let view = app
        .projection(&Default::default())
        .sample_browser()
        .unwrap();
    assert_eq!(view.query, "t");
    assert_eq!(view.filtered, 1);
    app.pointer_overlay(hit).unwrap();
    assert!(app
        .projection(&Default::default())
        .sample_browser()
        .is_some());
    assert!(!app.browser_accept_pending());
    assert!(app.document().project().racks.is_empty());
}
