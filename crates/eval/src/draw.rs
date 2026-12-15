//! The draws: numbers that look like chance and are the same every time they are asked
//! for. Nothing is remembered between two draws, so a song may be read in any order,
//! from any step, and sound the same.

use cadence_id::NodeId;

const GOLDEN: u64 = 0x9e37_79b9_7f4a_7c15;
const FIRST_MIX: u64 = 0xbf58_476d_1ce4_e5b9;
const SECOND_MIX: u64 = 0x94d0_49bb_1331_11eb;
const PLACE_MIX: u64 = 0x517c_c1b7_2722_0a95;

/// The seed of the draw that picks an arpeggio's next note in random order.
pub(crate) const ARP_SEED: u32 = 0x4152_5021;

fn mixed(mut bits: u64) -> u64 {
    bits = (bits ^ (bits >> 30)).wrapping_mul(FIRST_MIX);
    bits = (bits ^ (bits >> 27)).wrapping_mul(SECOND_MIX);
    bits ^ (bits >> 31)
}

/// A draw from nothing up to, and never reaching, one: the same for the same seed, node,
/// step and place among whatever the step holds.
pub(crate) fn draw(seed: u32, node: NodeId, step: i64, place: u32) -> f32 {
    let bits = u64::from(seed).wrapping_mul(GOLDEN)
        ^ node.get().wrapping_mul(FIRST_MIX)
        ^ (step as u64).wrapping_mul(SECOND_MIX)
        ^ u64::from(place).wrapping_mul(PLACE_MIX);
    (mixed(bits) >> 40) as f32 / 16_777_216.0
}

/// How far between its two ends a seeded curve holds at one of its steps: from nothing
/// to one, both reached.
pub(crate) fn held(seed: u64, step: u64) -> f32 {
    let bits = mixed(seed.wrapping_add(step.wrapping_mul(GOLDEN)));
    (bits >> 40) as f32 / 16_777_215.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_id::id;

    #[test]
    fn a_draw_is_the_same_every_time_and_differs_by_seed_node_step_and_place() {
        let node = id!(NodeId(7));
        let first = draw(42, node, 3, 0);
        assert_eq!(first, draw(42, node, 3, 0));
        assert_ne!(first, draw(43, node, 3, 0));
        assert_ne!(first, draw(42, id!(NodeId(8)), 3, 0));
        assert_ne!(first, draw(42, node, 4, 0));
        assert_ne!(first, draw(42, node, 3, 1));
    }

    #[test]
    fn draws_stay_below_one_and_spread_evenly_over_steps_before_and_after_zero() {
        let node = id!(NodeId(7));
        let draws: Vec<f32> = (-32..96).map(|step| draw(42, node, step, 0)).collect();
        assert!(draws.iter().all(|drawn| (0.0..1.0).contains(drawn)));
        let mean = draws.iter().sum::<f32>() / draws.len() as f32;
        assert!((0.35..=0.65).contains(&mean), "mean {mean}");
    }

    #[test]
    fn a_seeded_curve_holds_between_its_ends() {
        let held: Vec<f32> = (0..64).map(|step| held(9, step)).collect();
        assert!(held.iter().all(|share| (0.0..=1.0).contains(share)));
        assert_ne!(held[0], held[1]);
        assert_eq!(held[5], super::held(9, 5));
    }
}
