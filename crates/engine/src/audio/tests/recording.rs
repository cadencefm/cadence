use super::*;
use crate::audio::input::{process_input_slice, InputMeterState};
use cadence_core::mixer::{EffectKind, LimiterPatch};
use cadence_core::runtime::{CaptureArmSpec, CapturePhase, CaptureSpan};

const OUTPUT_RATE: u32 = 48_000;
const OUTPUT_BLOCK: usize = 512;
const INPUT_BLOCK: usize = 256;

/// A session whose input counts its own frames, so a recording shows which of them it kept.
struct Session {
    shared: Arc<Shared>,
    engine: Engine,
    meters: InputMeterState,
    input_rate: u32,
    rendered: usize,
    heard: usize,
}

impl Session {
    /// One bar is 2 s, and Limiters on Master delay it.
    fn new(input_rate: u32, limiters: u64) -> Self {
        let mut project = rack_project(64, Vec::new(), RackPatch::default_synth());
        project.bpm = cadence_core::domain::Bpm::new(120.0).unwrap();
        project.master.chain = (1..=limiters)
            .map(|id| EffectDevice {
                id: 900 + id,
                name: "Limiter".into(),
                bypassed: false,
                kind: EffectKind::Limiter(LimiterPatch::default()),
            })
            .collect();
        let shared = Shared::new_arc();
        shared.sample_rate.store(OUTPUT_RATE, Ordering::Relaxed);
        shared
            .output
            .buffer_frames
            .store(OUTPUT_BLOCK as u32, Ordering::Release);
        shared.playing.store(true, Ordering::Release);
        let score = project.compile().unwrap();
        Self {
            engine: Engine::new(score, Vec::new(), OUTPUT_RATE, Arc::clone(&shared)),
            meters: InputMeterState::new(input_rate),
            shared,
            input_rate,
            rendered: 0,
            heard: 0,
        }
    }

    fn value(frame: usize) -> f32 {
        frame as f32 / 1_048_576.0
    }

    /// Render a block, then hear every input block that is due by then.
    fn run_block(&mut self) {
        let mut out = [[0.0; 2]; OUTPUT_BLOCK];
        self.engine.render_block(&mut out);
        self.rendered += OUTPUT_BLOCK;
        let due = self.rendered * self.input_rate as usize / OUTPUT_RATE as usize;
        while self.heard + INPUT_BLOCK <= due {
            let block: Vec<f32> = (self.heard..self.heard + INPUT_BLOCK)
                .flat_map(|frame| [Self::value(frame); 2])
                .collect();
            process_input_slice(&mut self.meters, &self.shared, &block, 2, self.input_rate);
            self.heard += INPUT_BLOCK;
        }
    }

    /// Run until the recording is sealed, and return the frames it collected.
    fn record(&mut self, stop_after: Option<Duration>) -> Vec<[f32; 2]> {
        let mut frames = Vec::new();
        let mut recorded = 0;
        for _ in 0..1_000 {
            self.run_block();
            let read = &self.shared.capture_spsc.rx.read;
            let written = self.shared.capture_spsc.tx.write.load(Ordering::Acquire);
            for at in read.load(Ordering::Acquire)..written {
                let slot = &self.shared.capture_ring[at as usize % self.shared.capture_ring.len()];
                frames.push([0, 1].map(|ch| f32::from_bits(slot[ch].load(Ordering::Relaxed))));
            }
            read.store(written, Ordering::Release);
            let phase = self.shared.capture_phase();
            if phase == CapturePhase::Recording {
                recorded += OUTPUT_BLOCK;
                if stop_after.is_some_and(|after| {
                    recorded as f64 / f64::from(OUTPUT_RATE) >= after.as_secs_f64()
                }) {
                    let step = self.shared.output.next_step.load(Ordering::Acquire);
                    self.shared.close_capture(step, None);
                }
            }
            if phase == CapturePhase::Idle && !frames.is_empty() {
                return frames;
            }
        }
        panic!("the recording never ended");
    }
}

fn keep(frames: &[[f32; 2]], rate: u32, span: CaptureSpan) -> Vec<f32> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("take.wav");
    finalize_recording_wav(frames, rate, span, &file).unwrap();
    let take = cadence_core::sampler::load_sample_file(&file, None).unwrap();
    take.left.to_vec()
}

#[test]
fn a_recorded_bar_lasts_a_bar_and_keeps_its_end_however_late_the_mix_is() {
    for (input_rate, limiters, latency_trim_ms) in [
        (48_000, 0, 0.0),
        (48_000, 4, 0.0),
        (44_100, 4, 0.0),
        (16_000, 4, 0.0),
        (96_000, 4, 12.5),
        (48_000, 4, -8.0),
        (48_000, 4, -60.0),
    ] {
        let case = format!("{input_rate} Hz, {limiters} limiters, {latency_trim_ms} ms");
        let mut session = Session::new(input_rate, limiters);
        session.run_block();
        session.shared.arm_capture(CaptureArmSpec {
            quantized: true,
            punch_in_step: 16,
            punch_out_step: Some(32),
            latency_trim_ms,
        });
        let frames = session.record(None);
        let span = session.shared.capture_span();
        let take = keep(&frames, input_rate, span);

        let bar = 2 * input_rate as usize;
        assert_eq!(take.len(), bar, "{case}");
        // Frame `i` is the one the musician played `i` frames into the bar, right to both ends. A
        // trim that reaches back before the recording began finds nothing there.
        let first = (frames[0][0] * 1_048_576.0) as isize + span.latency as isize;
        let unheard = usize::try_from(-span.latency).unwrap_or(0);
        assert!(take[..unheard].iter().all(|x| *x == 0.0), "{case}");
        for i in [unheard, bar / 2, bar - 1] {
            let expected = Session::value((first + i as isize) as usize);
            assert!((take[i] - expected).abs() < 2e-7, "{case}: frame {i}");
        }
        // The bar began at 2 s, and what it asked for is heard this much later.
        let delays = [OUTPUT_BLOCK, session.engine_delay()].map(|n| n as f64 / 48_000.0);
        let seconds = delays[0] + delays[1] + f64::from(latency_trim_ms) / 1_000.0;
        let latency = INPUT_BLOCK as f64 + seconds * f64::from(input_rate);
        assert!((f64::from(span.latency) - latency).abs() <= 1.0, "{case}");
    }
}

impl Session {
    fn engine_delay(&self) -> usize {
        self.shared.read_health().pdc_latency_frames as usize
    }
}

#[test]
fn a_recording_the_musician_stops_keeps_everything_up_to_the_stop() {
    for quantized in [true, false] {
        let mut session = Session::new(48_000, 4);
        session.run_block();
        session.shared.arm_capture(CaptureArmSpec {
            quantized,
            punch_in_step: 2,
            punch_out_step: None,
            latency_trim_ms: 0.0,
        });
        let frames = session.record(Some(Duration::from_millis(500)));
        let span = session.shared.capture_span();
        assert_eq!(span.length, None);
        // Only a recording that follows the song leaves its first moments out.
        assert_eq!(span.latency > 0, quantized);
        let take = keep(&frames, 48_000, span);
        let round_trip = INPUT_BLOCK + OUTPUT_BLOCK + session.engine_delay();
        let kept = take.len() + if quantized { round_trip } else { 0 };
        assert_eq!(kept, frames.len());
        assert!(
            frames.len() >= 24_000 + round_trip - INPUT_BLOCK,
            "{}",
            frames.len()
        );
    }
}

#[test]
fn a_free_recording_never_takes_the_length_of_one_before_it() {
    let mut session = Session::new(48_000, 0);
    let spec = CaptureArmSpec {
        quantized: true,
        punch_in_step: 1,
        punch_out_step: Some(1_000),
        latency_trim_ms: 0.0,
    };
    session.shared.arm_capture(spec);
    session.record(Some(Duration::from_millis(100)));
    session.shared.arm_capture(CaptureArmSpec {
        quantized: false,
        punch_out_step: None,
        ..spec
    });
    session.run_block();
    let step = session.shared.output.next_step.load(Ordering::Acquire);
    let song_ends = Some(9_000_000);
    session.shared.close_capture(step, song_ends);
    assert_eq!(session.shared.capture_span().length, None);
}

#[test]
fn a_new_audio_device_never_cuts_a_running_recording_short() {
    let mut session = Session::new(48_000, 0);
    session.run_block();
    session.shared.arm_capture(CaptureArmSpec {
        quantized: true,
        punch_in_step: 1,
        punch_out_step: Some(16),
        latency_trim_ms: 0.0,
    });
    for _ in 0..20 {
        session.run_block();
    }
    assert_eq!(session.shared.capture_phase(), CapturePhase::Recording);
    let project = rack_project(64, Vec::new(), RackPatch::default_synth());
    let score = project.compile().unwrap();
    session.engine = Engine::new(score, Vec::new(), OUTPUT_RATE, Arc::clone(&session.shared));
    session.record(None);
    assert_eq!(session.shared.capture_span().length, None);
}
