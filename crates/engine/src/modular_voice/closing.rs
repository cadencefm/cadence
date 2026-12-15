//! A level that is open until it is closed, and then falls from wherever it was along
//! a decay: the gate of a zone with no envelope that decides its length, and a
//! sampler's own release.

use cadence_dsp::env::HoldDecayEnv;
use cadence_dsp::fade::TAIL_SILENCE_FLOOR;

/// Open, or falling along a [`HoldDecayEnv`] from where it was when it was closed.
#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct Closing {
    /// How far open it was when it last began to fall, and its fall since.
    fall: Option<(f64, HoldDecayEnv)>,
}

impl Closing {
    pub(in crate::modular_voice) const OPEN: Self = Self { fall: None };

    /// How far open it is, from all the way to not at all.
    #[inline]
    pub(in crate::modular_voice) fn level(&self) -> f64 {
        self.fall.map_or(1.0, |(from, fall)| from * fall.level())
    }

    #[inline]
    pub(in crate::modular_voice) fn is_closing(&self) -> bool {
        self.fall.is_some()
    }

    /// Whether it has fallen below what is heard.
    #[inline]
    pub(in crate::modular_voice) fn is_shut(&self) -> bool {
        self.level() < TAIL_SILENCE_FLOOR
    }

    /// Falls along `fall` from where it is now, whether open or already falling.
    #[inline]
    pub(in crate::modular_voice) fn close(&mut self, fall: HoldDecayEnv) {
        self.fall = Some((self.level(), fall));
    }

    /// How far open it is for this frame, and moves on by one.
    #[inline]
    pub(in crate::modular_voice) fn next(&mut self) -> f64 {
        match &mut self.fall {
            Some((from, fall)) => *from * fall.next_sample(),
            None => 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Closing;
    use cadence_dsp::env::HoldDecayEnv;

    const RATE: f64 = 48_000.0;

    /// A fall of 60 dB in so many milliseconds.
    fn fall(ms: f32) -> HoldDecayEnv {
        HoldDecayEnv::new(RATE, 0.0, ms)
    }

    #[test]
    fn it_is_open_until_it_is_closed_and_then_falls_sixty_decibels_in_its_time() {
        let mut gate = Closing::OPEN;
        assert!((0..100).all(|_| gate.next() == 1.0) && !gate.is_closing());
        gate.close(fall(10.0));
        // Its first frame is still open, and ten milliseconds on it is 60 dB down.
        assert_eq!(gate.next(), 1.0);
        for _ in 1..480 {
            gate.next();
        }
        assert!((gate.level() - 1e-3).abs() < 1e-6, "{}", gate.level());
        // It goes on to below what is heard, and is shut.
        let mut frames = 480;
        while !gate.is_shut() {
            gate.next();
            frames += 1;
            assert!(frames < 4_800, "{}", gate.level());
        }
        // 140 dB down is seven-thirds of 60 dB down.
        assert!((frames as f64 - 480.0 * 7.0 / 3.0).abs() < 2.0, "{frames}");
        assert_eq!(gate.next(), 0.0);
    }

    #[test]
    fn closed_again_as_it_falls_it_falls_from_where_it_is_along_the_new_fall() {
        let mut gate = Closing::OPEN;
        gate.close(fall(10.0));
        for _ in 0..240 {
            gate.next();
        }
        let halfway = gate.level();
        assert!(
            (halfway - 10f64.powf(-1.5)).abs() < 1e-6,
            "30 dB down: {halfway}"
        );
        gate.close(fall(2.0));
        assert_eq!(gate.next(), halfway);
        for _ in 1..96 {
            gate.next();
        }
        assert!((gate.level() / halfway - 1e-3).abs() < 1e-6);
    }
}
