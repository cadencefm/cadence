//! Rhythms made by rule.

/// Whether a step is a hit when `pulses` hits are spread as evenly as they go over
/// `steps` steps and turned by `rotation`. Steps run on either way, coming round every
/// `steps`.
pub fn euclidean_hit(pulses: u16, steps: u16, rotation: i16, step: i64) -> bool {
    if steps == 0 || pulses == 0 {
        return false;
    }
    let (hits, round) = (i64::from(pulses.min(steps)), i64::from(steps));
    let turned = i64::from(rotation).rem_euclid(round);
    let at = (step.rem_euclid(round) - turned).rem_euclid(round);
    (at * hits) % round < hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_over_eight_is_the_tresillo() {
        let hits = |rotation| {
            (0..8)
                .map(|step| euclidean_hit(3, 8, rotation, step))
                .collect::<Vec<_>>()
        };
        let tresillo = [true, false, false, true, false, false, true, false];
        assert_eq!(hits(0), tresillo);
        assert_eq!(
            hits(1),
            [false, true, false, false, true, false, false, true]
        );
        assert_eq!(euclidean_hit(3, 8, 0, -8), euclidean_hit(3, 8, 0, 0));
        assert_eq!(euclidean_hit(3, 8, 0, 11), euclidean_hit(3, 8, 0, 3));
        assert!((0..4).all(|step| euclidean_hit(9, 4, 0, step)));
        assert!(!euclidean_hit(0, 8, 0, 0) && !euclidean_hit(3, 0, 0, 0));
    }

    #[test]
    fn every_step_a_number_holds_comes_round() {
        for rotation in [i16::MIN, -3, 0, 5, i16::MAX] {
            for step in [i64::MIN, i64::MIN + 1, -1, 0, i64::MAX - 1, i64::MAX] {
                let round = step.rem_euclid(8);
                assert_eq!(
                    euclidean_hit(3, 8, rotation, step),
                    euclidean_hit(3, 8, rotation, round),
                    "{step} turned by {rotation}"
                );
            }
        }
    }
}
