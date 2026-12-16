use super::*;

fn response(rate: u32, cutoff: f32, resonance: f32) -> (f64, f64) {
    let mut patch = RackPatch::default_sampler();
    patch.panel_pins.clear();
    patch.zones = vec![RackZone::blank_sample(1, "Probe")];
    sampler_mut(&mut patch).path = Some("./test.wav".into());
    patch.cutoff_hz = cutoff;
    patch.resonance = resonance;
    let note = NoteEvent::midi(0, 60)
        .with_velocity(Velocity::MAX)
        .with_gate(NoteGate::new(4.).unwrap());
    let mut project = rack_project(16, vec![note], patch);
    project.bpm = cadence_core::domain::Bpm::new(120.).unwrap();
    let score = project.compile().unwrap();
    let sample = synthetic_sample(rate as usize / 4, rate, 16_000.);
    let bank = vec![(module_sample_key(1, 1, 1), sample)];
    let (_, audio) = render_schedule_f32(&[(0, &score)], 0, 1, bank, rate).unwrap();
    let n = rate as usize / 20;
    let mut sine = 0.;
    let mut cosine = 0.;
    for (i, frame) in audio.iter().enumerate().skip(n).take(n) {
        let phase = std::f64::consts::TAU * 16000. * i as f64 / f64::from(rate);
        let (s, c) = phase.sin_cos();
        sine += s * f64::from(frame[0]);
        cosine += c * f64::from(frame[0]);
    }
    (
        20. * (2. * sine.hypot(cosine) / n as f64).log10(),
        cosine.atan2(sine).to_degrees(),
    )
}

#[test]
fn rack_low_pass_small_edits_keep_level_and_phase_continuous() {
    let mut worst_db = 0.0_f64;
    let mut worst_degrees = 0.0_f64;
    for rate in [44_100, 48_000, 96_000, 192_000] {
        for ((a, q), (b, r)) in [
            ((17_999., 0.), (18_000., 0.)),
            ((18_999., 0.), (19_000., 0.)),
            ((19_899., 0.), (19_900., 0.)),
            ((19_999., 0.), (20_000., 0.)),
            ((20_000., 0.001), (20_000., 0.0011)),
            ((20_000., 0.0599), (20_000., 0.0600)),
            ((20_000., 0.1199), (20_000., 0.12)),
        ] {
            let left = response(rate, a, q);
            let right = response(rate, b, r);
            let db = (left.0 - right.0).abs();
            let degrees = (left.1 - right.1).abs();
            worst_db = worst_db.max(db);
            worst_degrees = worst_degrees.max(degrees);
            assert!(
                db < 0.01 && degrees < 0.1,
                "{rate} Hz: ({a}, {q}) -> ({b}, {r}): {left:?} -> {right:?}"
            );
        }
    }
    eprintln!("16 kHz maximum adjacent change {worst_db:.6} dB, {worst_degrees:.6} degrees");
}
