//! What an instrument does to each of its voices on the way out: its level together
//! with the zone's, its place in the stereo field, and its low-pass filter.

use super::given::Given;
use cadence_dsp::filter::{
    FilterMode, Svf, SvfCoeffs, SVF_BYPASS_CUTOFF_HZ, SVF_BYPASS_RESONANCE_EPS,
};
use cadence_dsp::finite::{flush_denormal, sanitize_sample};
use cadence_dsp::gain::{pan_stereo_balance_f64, stereo_mid};
use cadence_dsp::rate::{control_stride_mask, sanitize_sample_rate};
use cadence_dsp::smooth::{one_pole_coeff_ms, LogSmoother, Smoother};
use cadence_sound::instrument::RackParam;

/// How often the filter's coefficients are worked out again while its cutoff or its
/// resonance moves.
const FILTER_CONTROL_RATE_HZ: f64 = 6_000.0;
/// How long the level, the pan, the cutoff and the resonance take to come to where
/// they are sent.
const GLIDE_MS: f32 = 4.0;

/// The lowest and the highest cutoff the instrument's filter takes.
fn cutoff_span() -> (f64, f64) {
    let span = RackParam::Cutoff.spec().span();
    (f64::from(span.low), f64::from(span.high))
}

/// Whether a filter at this cutoff and resonance changes what passes through it.
fn filters(cutoff_hz: f64, resonance: f32) -> bool {
    cutoff_hz < f64::from(SVF_BYPASS_CUTOFF_HZ) || resonance > SVF_BYPASS_RESONANCE_EPS
}

/// What became of the frames a voice rendered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shaped {
    /// How many frames were given out.
    pub(super) frames: usize,
    /// The last of them, when there was one.
    pub(super) last: Option<[f32; 2]>,
    /// Whether the voice has finished and nothing of it rings on in the filter.
    pub(super) over: bool,
}

/// The shaping of one voice.
#[derive(Debug)]
pub(super) struct Shaping {
    sample_rate: f64,
    level: Smoother,
    pan: Smoother,
    /// The pan the two channel gains were worked out for, and the gains.
    balance: (u64, [f64; 2]),
    cutoff: LogSmoother,
    cutoff_coeff: f64,
    resonance: Smoother,
    filter: Svf,
    coeffs: SvfCoeffs,
    /// The cutoff and the resonance `coeffs` were worked out for.
    coeffs_for: (u64, u32),
    /// Counts frames round to the next at which `coeffs` may be worked out again.
    stride: u32,
    stride_mask: u32,
    filtering: bool,
}

impl Shaping {
    /// At unity, centred, with the filter open.
    pub(super) fn new(sample_rate: f64) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        let (lowest, highest) = cutoff_span();
        Self {
            sample_rate: sr,
            level: Smoother::new(1.0, GLIDE_MS, sr),
            pan: Smoother::new(0.0, GLIDE_MS, sr),
            balance: (0.0_f64.to_bits(), [1.0, 1.0]),
            cutoff: LogSmoother::new_clamped(highest, lowest, highest),
            cutoff_coeff: one_pole_coeff_ms(GLIDE_MS, sr),
            resonance: Smoother::new(0.0, GLIDE_MS, sr),
            filter: Svf::default(),
            coeffs: SvfCoeffs::new(sr, highest, 0.0),
            coeffs_for: (highest.to_bits(), 0.0_f32.to_bits()),
            stride: 0,
            stride_mask: control_stride_mask(sr, FILTER_CONTROL_RATE_HZ),
            filtering: false,
        }
    }

    /// The level it is at, as a factor.
    pub(super) fn level(&self) -> f32 {
        self.level.current() as f32
    }

    /// Empties the filter, as for a voice that has stopped.
    pub(super) fn clear(&mut self) {
        self.filter.reset();
        self.filtering = false;
    }

    fn balance(pan: f64) -> [f64; 2] {
        if pan == 0.0 {
            [1.0, 1.0]
        } else {
            pan_stereo_balance_f64(pan)
        }
    }

    /// Puts everything at once where a note has it, for a voice that starts from
    /// rest.
    pub(super) fn snap(&mut self, given: &Given, sample_rate: f64) {
        let sr = sanitize_sample_rate(sample_rate);
        self.sample_rate = sr;
        let (lowest, highest) = cutoff_span();
        let common = given.common();
        let pan = f64::from(common.pan());
        let cutoff = f64::from(common.cutoff_hz());
        let resonance = common.resonance();
        self.level = Smoother::new(f64::from(given.level()), GLIDE_MS, sr);
        self.pan = Smoother::new(pan, GLIDE_MS, sr);
        self.balance = (pan.to_bits(), Self::balance(pan));
        self.cutoff = LogSmoother::new_clamped(cutoff, lowest, highest);
        self.cutoff_coeff = one_pole_coeff_ms(GLIDE_MS, sr);
        self.resonance = Smoother::new(f64::from(resonance), GLIDE_MS, sr);
        self.filter.reset();
        self.stride = 0;
        self.stride_mask = control_stride_mask(sr, FILTER_CONTROL_RATE_HZ);
        self.filtering = filters(cutoff, resonance);
        if self.filtering {
            self.coeffs_for = (cutoff.to_bits(), resonance.to_bits());
            self.coeffs = SvfCoeffs::new(sr, cutoff, resonance);
        }
    }

    /// Sends everything towards where a note now has it, for a voice that is
    /// sounding. The filter keeps what is ringing in it.
    pub(super) fn aim(&mut self, given: &Given) {
        let common = given.common();
        self.level.set_target(f64::from(given.level()));
        self.pan.set_target(f64::from(common.pan()));
        self.cutoff.set_target(f64::from(common.cutoff_hz()));
        self.resonance.set_target(f64::from(common.resonance()));
    }

    /// The two channel gains at a pan, worked out only when the pan has moved.
    #[inline]
    fn gains_at(&mut self, pan: f64) -> [f64; 2] {
        let bits = pan.to_bits();
        if bits != self.balance.0 {
            self.balance = (bits, Self::balance(pan));
        }
        self.balance.1
    }

    /// Shapes what a voice rendered into `raw`, of which the voice itself made the
    /// first `ran` frames, and adds it to `out` and, as one channel, to `scope`.
    /// `finished` says the voice itself is over. All of `raw` is shaped while the
    /// filter has something to ring out; `out` and `scope` are as long as `raw`.
    pub(super) fn run(
        &mut self,
        raw: &[[f32; 2]],
        ran: usize,
        finished: bool,
        out: &mut [[f32; 2]],
        mut scope: Option<&mut [f32]>,
    ) -> Shaped {
        let frames = raw.len().min(out.len());
        let mut last = None;
        let mut give = |i: usize, output: [f32; 2]| {
            out[i][0] += output[0];
            out[i][1] += output[1];
            if let Some(scope) = scope.as_deref_mut() {
                scope[i] += stereo_mid(output);
            }
            last = Some(output);
        };
        let settled = self.level.is_settled()
            && self.pan.is_settled()
            && self.cutoff.is_settled()
            && self.resonance.is_settled();

        if settled {
            let level = self.level.next();
            let pan = self.pan.next();
            let cutoff = self.cutoff.step(self.cutoff_coeff);
            let resonance = self.resonance.next() as f32;
            let [left, right] = self.gains_at(pan);
            let (scale_l, scale_r) = (left * level, right * level);

            if !filters(cutoff, resonance) {
                if self.filtering {
                    self.clear();
                }
                // A voice that rendered nothing still gives out one silent frame.
                let heard = if ran == 0 { 1 } else { ran }.min(frames);
                for (i, raw) in raw.iter().enumerate().take(heard) {
                    let output = [
                        flush_denormal(sanitize_sample((f64::from(raw[0]) * scale_l) as f32)),
                        flush_denormal(sanitize_sample((f64::from(raw[1]) * scale_r) as f32)),
                    ];
                    give(i, output);
                }
                return Shaped {
                    frames: heard,
                    last,
                    over: finished,
                };
            }

            let coeffs_for = (cutoff.to_bits(), resonance.to_bits());
            if self.filtering && coeffs_for == self.coeffs_for {
                let coeffs = self.coeffs;
                let mut heard = 0usize;
                let mut over = false;
                for (i, raw) in raw.iter().enumerate().take(frames) {
                    let stereo = self.filter.process_stereo(
                        [f64::from(raw[0]), f64::from(raw[1])],
                        coeffs,
                        FilterMode::LowPass,
                    );
                    let output = [
                        flush_denormal(sanitize_sample((stereo[0] * scale_l) as f32)),
                        flush_denormal(sanitize_sample((stereo[1] * scale_r) as f32)),
                    ];
                    give(i, output);
                    heard += 1;
                    if i + 1 >= ran && finished && self.filter.quiet() {
                        over = true;
                        break;
                    }
                }
                self.stride = self.stride.wrapping_add(heard as u32) & self.stride_mask;
                return Shaped {
                    frames: heard,
                    last,
                    over,
                };
            }
        }

        // Something is moving, or the filter has just come in: frame by frame.
        let mut heard = 0usize;
        let mut over = false;
        for (i, raw) in raw.iter().enumerate().take(frames) {
            let level = self.level.next();
            let pan = self.pan.next();
            let cutoff = self.cutoff.step(self.cutoff_coeff);
            let resonance = self.resonance.next() as f32;

            let mut stereo = [f64::from(raw[0]), f64::from(raw[1])];
            if filters(cutoff, resonance) {
                let coeffs_for = (cutoff.to_bits(), resonance.to_bits());
                let stale = self.stride == 0 && coeffs_for != self.coeffs_for;
                if !self.filtering || stale {
                    self.coeffs_for = coeffs_for;
                    self.coeffs = SvfCoeffs::new(self.sample_rate, cutoff, resonance);
                }
                self.stride = self.stride.wrapping_add(1) & self.stride_mask;
                self.filtering = true;
                stereo = self
                    .filter
                    .process_stereo(stereo, self.coeffs, FilterMode::LowPass);
            } else if self.filtering {
                self.clear();
            }

            let [left, right] = self.gains_at(pan);
            let output = [
                flush_denormal(sanitize_sample((stereo[0] * left * level) as f32)),
                flush_denormal(sanitize_sample((stereo[1] * right * level) as f32)),
            ];
            give(i, output);
            heard += 1;
            if i + 1 >= ran && finished && self.filter.quiet() {
                over = true;
                break;
            }
        }
        Shaped {
            frames: heard,
            last,
            over,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap_probe::assert_no_heap_operations;
    use crate::voices::fixture::{short_zone, RATE};
    use cadence_dsp::level::db_to_lin;
    use cadence_sound::instrument::Common;
    use std::f64::consts::TAU;

    /// What a note is given by an instrument at rest but for these, and a zone at
    /// rest.
    fn given(set: &[(RackParam, f32)]) -> Given {
        let mut common = Common::default();
        for &(param, value) in set {
            common.set_param(param, value).unwrap();
        }
        Given::written(common, &short_zone())
    }

    fn snapped(set: &[(RackParam, f32)]) -> Shaping {
        let mut shaping = Shaping::new(RATE);
        shaping.snap(&given(set), RATE);
        shaping
    }

    /// Shapes `raw`, all of it the voice's own, into silence.
    fn shaped(shaping: &mut Shaping, raw: &[[f32; 2]], finished: bool) -> (Vec<[f32; 2]>, Shaped) {
        let mut out = vec![[0.0; 2]; raw.len()];
        let done = shaping.run(raw, raw.len(), finished, &mut out, None);
        (out, done)
    }

    fn loudest(frames: &[[f32; 2]]) -> f32 {
        let peak = frames
            .iter()
            .map(|frame| frame[0].abs().max(frame[1].abs()));
        peak.fold(0.0, f32::max)
    }

    #[test]
    fn an_instrument_at_rest_passes_a_voice_as_it_is() {
        let raw: Vec<[f32; 2]> = (0..64).map(|n| [n as f32 / 64.0, -0.25]).collect();
        let mut shaping = snapped(&[]);
        let mut out = vec![[1.0_f32; 2]; 64];
        let mut scope = vec![0.5_f32; 64];
        let done = shaping.run(&raw, 64, false, &mut out, Some(&mut scope));
        assert_eq!(
            (done.frames, done.over, done.last),
            (64, false, Some(raw[63]))
        );
        for ((raw, out), scope) in raw.iter().zip(&out).zip(&scope) {
            // What is there already is added to.
            assert_eq!(*out, [1.0 + raw[0], 1.0 + raw[1]]);
            assert_eq!(*scope, 0.5 + stereo_mid(*raw));
        }
        assert_eq!(shaping.level(), 1.0);
    }

    #[test]
    fn a_wide_open_filter_is_not_run_at_any_rate_and_a_closed_one_is() {
        for (rate, pitch) in [
            (24_000.0, 8_500.0),
            (44_100.0, 16_000.0),
            (96_000.0, 16_000.0),
        ] {
            let sine: Vec<[f32; 2]> = (0..4_096)
                .map(|n| [(TAU * pitch * f64::from(n) / rate).sin() as f32 * 0.5; 2])
                .collect();
            let through = |set: &[(RackParam, f32)]| {
                let mut shaping = Shaping::new(rate);
                shaping.snap(&given(set), rate);
                let mut out = Vec::new();
                for block in sine.chunks(64) {
                    out.extend(shaped(&mut shaping, block, false).0);
                }
                out
            };
            // Open as far as it goes, a filter would still colour a pitch this near the
            // top of a slow rate: what comes out is what went in.
            assert_eq!(through(&[(RackParam::Cutoff, 20_000.0)]), sine, "at {rate}");
            let closed = through(&[(RackParam::Cutoff, 2_000.0)]);
            assert!(loudest(&closed[2_048..]) < 0.5 * 0.2, "at {rate}");
        }
    }

    #[test]
    fn a_voice_with_no_filter_ends_when_it_is_over_and_gives_out_what_it_rendered() {
        let raw = [[0.25_f32; 2]; 64];
        let mut shaping = snapped(&[]);
        let mut out = [[0.0_f32; 2]; 64];
        // The voice rendered 10 frames and was over.
        let done = shaping.run(&raw, 10, true, &mut out, None);
        assert_eq!((done.frames, done.over), (10, true));
        assert_eq!((out[9], out[10]), ([0.25; 2], [0.0; 2]));
        // One that rendered nothing still gives out a frame.
        let done = shaping.run(&[[0.0; 2]; 64], 0, true, &mut out, None);
        assert_eq!(
            (done.frames, done.over, done.last),
            (1, true, Some([0.0; 2]))
        );
    }

    #[test]
    fn the_level_is_the_instruments_and_the_zones_together_and_the_pan_a_balance() {
        let raw = [[0.5_f32; 2]; 8];
        let mut zone = short_zone();
        zone.set_param(cadence_sound::instrument::ZoneParam::Gain, -6.0)
            .unwrap();
        let mut common = Common::default();
        common.set_param(RackParam::Gain, -6.0).unwrap();
        common.set_param(RackParam::Pan, 0.5).unwrap();
        let mut shaping = Shaping::new(RATE);
        shaping.snap(&Given::written(common, &zone), RATE);

        let (out, _) = shaped(&mut shaping, &raw, false);
        let level = f64::from(db_to_lin(-12.0_f32));
        let [left, right] = pan_stereo_balance_f64(0.5);
        assert!((0.0..1.0).contains(&left) && right == 1.0);
        for frame in &out {
            assert!((f64::from(frame[0]) - 0.5 * left * level).abs() < 1e-6);
            assert!((f64::from(frame[1]) - 0.5 * right * level).abs() < 1e-6);
        }
        assert!((f64::from(shaping.level()) - level).abs() < 1e-6);
    }

    #[test]
    fn a_closed_filter_takes_the_top_off_and_rings_on_after_the_voice() {
        // The highest pitch there is, at full scale.
        let bright: Vec<[f32; 2]> = (0..256)
            .map(|n| if n % 2 == 0 { [1.0; 2] } else { [-1.0; 2] })
            .collect();
        let (open, _) = shaped(&mut snapped(&[]), &bright, false);
        assert_eq!(loudest(&open[128..]), 1.0);

        let closed = [(RackParam::Cutoff, 200.0), (RackParam::Resonance, 0.9)];
        let mut shaping = snapped(&closed);
        let (dull, done) = shaped(&mut shaping, &bright, false);
        assert!(loudest(&dull[128..]) < 0.01);
        assert!(!done.over);

        // A click through the resonant filter: the voice is over at once, and what
        // rings in the filter is heard out before the voice ends.
        let mut shaping = snapped(&closed);
        let mut click = [[0.0_f32; 2]; 64];
        click[0] = [1.0; 2];
        let mut out = [[0.0_f32; 2]; 64];
        let done = shaping.run(&click, 1, true, &mut out, None);
        assert_eq!((done.frames, done.over), (64, false));
        assert!(loudest(&out[32..]) > 1e-4);
        let mut blocks = 1;
        loop {
            let mut out = [[0.0_f32; 2]; 64];
            let done = shaping.run(&[[0.0; 2]; 64], 0, true, &mut out, None);
            blocks += 1;
            if done.over {
                break;
            }
            assert!(blocks < 2_000, "the filter never came to rest");
        }
        assert!(blocks > 4);
    }

    #[test]
    fn a_sounding_voice_glides_to_where_it_is_sent_and_one_from_rest_is_there_at_once() {
        let raw = [[1.0_f32; 2]; 64];
        let low = [(RackParam::Gain, -24.0)];
        let mut shaping = snapped(&[]);
        shaping.aim(&given(&low));
        let (first, _) = shaped(&mut shaping, &raw, false);
        // The first frame has moved little; a tenth of a second on it has arrived.
        assert!(first[0][0] > 0.9, "{}", first[0][0]);
        assert!(first.windows(2).all(|pair| pair[1][0] < pair[0][0]));
        for _ in 0..75 {
            shaped(&mut shaping, &raw, false);
        }
        let arrived = db_to_lin(-24.0);
        assert!((shaping.level() - arrived).abs() < 1e-4);

        // From rest the level is there at once, and a closed filter has nothing in it:
        // the first frame out is a small part of the first frame in.
        let closed = [(RackParam::Gain, -24.0), (RackParam::Cutoff, 400.0)];
        let mut from_rest = snapped(&closed);
        assert!((from_rest.level() - arrived).abs() < 1e-6);
        let (out, _) = shaped(&mut from_rest, &raw, false);
        assert!(out[0][0].abs() < 0.01 * arrived);
        assert!(out[63][0] > out[0][0]);

        // A filter that closes under a sounding voice comes in over the same glide.
        let mut closing = snapped(&[]);
        closing.aim(&given(&[(RackParam::Cutoff, 400.0)]));
        let bright: Vec<[f32; 2]> = (0..64)
            .map(|n| if n % 2 == 0 { [1.0; 2] } else { [-1.0; 2] })
            .collect();
        let (early, _) = shaped(&mut closing, &bright, false);
        for _ in 0..75 {
            shaped(&mut closing, &bright, false);
        }
        let (late, _) = shaped(&mut closing, &bright, false);
        assert!(loudest(&early[..8]) > 0.3);
        assert!(loudest(&late) < 0.01);
    }

    #[test]
    fn a_voice_is_shaped_without_the_heap() {
        let raw = [[0.5_f32; 2]; 64];
        let mut out = [[0.0_f32; 2]; 64];
        let mut scope = [0.0_f32; 64];
        let (rest, closed) = (given(&[]), given(&[(RackParam::Cutoff, 300.0)]));
        let mut shaping = Shaping::new(RATE);
        assert_no_heap_operations(|| {
            for round in 0..40 {
                match round % 10 {
                    0 => shaping.snap(&rest, RATE),
                    3 => shaping.aim(&closed),
                    6 => shaping.snap(&closed, RATE),
                    8 => shaping.aim(&rest),
                    _ => {}
                }
                shaping.run(&raw, 64, round % 7 == 0, &mut out, Some(&mut scope));
            }
            shaping.clear();
        });
    }
}
