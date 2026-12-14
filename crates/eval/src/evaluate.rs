//! Pure, deterministic musical node evaluation with fractional sub-step
//! timing (`offset ∈ [0.0, 1.0)`) and stateless seeded RNG.
//!
//! Offline rendering, the live ring window, and UI projection all evaluate
//! nodes through this module so they are guaranteed to agree 100%.

use cadence_model::material::{Id, NodeValue, Project};
use cadence_music::event::NoteEvent;
use anyhow::Result;
use crate::evaluator::EvalContext;
use crate::evaluator::Evaluator;

/// 64-bit golden-ratio Weyl sequence constant (`floor(2^64 / phi)`).
pub const GOLDEN_RATIO_64: u64 = 0x9e37_79b9_7f4a_7c15;
/// SplitMix64 mixing multiplier 1 (Stafford Mix13).
pub const SPLITMIX64_MUL1: u64 = 0xbf58_476d_1ce4_e5b9;
/// SplitMix64 mixing multiplier 2 (Stafford Mix13).
pub const SPLITMIX64_MUL2: u64 = 0x94d0_49bb_1331_11eb;
/// 64-bit salt mixing constant for independent hash domains.
const SPLITMIX64_SALT_MUL: u64 = 0x517c_c1b7_2722_0a95;

/// Pure stateless SplitMix64 finalizer (Stafford Mix13), mapping any `u64`
/// deterministically to a well-avalanched `u64`.
#[inline]
pub const fn splitmix64(mut v: u64) -> u64 {
    v = (v ^ (v >> 30)).wrapping_mul(SPLITMIX64_MUL1);
    v = (v ^ (v >> 27)).wrapping_mul(SPLITMIX64_MUL2);
    v ^ (v >> 31)
}

/// Pure stateless SplitMix64 hash mapping `(seed, node_id, step, salt)`
/// deterministically into `[0.0, 1.0)`. Zero mutable RNG state; safe to query
/// in any order (offline, live sliding window, or UI scroll).
#[inline]
pub fn det_hash(seed: u32, node_id: Id, step: i64, salt: u32) -> f32 {
    let mixed = u64::from(seed).wrapping_mul(GOLDEN_RATIO_64)
        ^ node_id.wrapping_mul(SPLITMIX64_MUL1)
        ^ (step as u64).wrapping_mul(SPLITMIX64_MUL2)
        ^ u64::from(salt).wrapping_mul(SPLITMIX64_SALT_MUL);
    ((splitmix64(mixed) >> 40) as f32) / 16_777_216.0
}

/// One evaluated musical note hit occurring inside a single 16th-note step.
#[derive(Clone, Debug, PartialEq)]
pub struct EvaluatedEvent {
    /// Fractional position within the 16th-note step: `0.0 <= offset < 1.0`.
    /// `0.0` fires on the exact step boundary; non-zero offsets drive sub-step
    /// swing, ratchets, retriggers, triplets, and multi-event slots.
    pub offset: f32,
    /// Resolved note event (pitch, chord tones, velocity, gate).
    pub event: NoteEvent,
    /// Per-note control locks attached by `TransformOp::Control` stages along the chain.
    pub controls: Vec<(String, f32)>,
}

/// Pure evaluation of any Notes-typed node on its own at integer 16th-note `step`,
/// appending 0, 1, or many sub-step `EvaluatedEvent`s into `out` sorted by `offset`.
pub fn evaluate_notes_into(
    project: &Project,
    node_id: Id,
    step: i64,
    out: &mut Vec<EvaluatedEvent>,
) -> Result<()> {
    evaluate_notes_in(project, &Evaluator::new(&project).definition_context(), node_id, step, out)
}

/// The same evaluation in a context: the key, inherited harmony, song clock, and
/// live parameter values of the step the events sound at ([`Project::context_at`]).
pub fn evaluate_notes_in(
    project: &Project,
    ctx: &EvalContext<'_>,
    node_id: Id,
    step: i64,
    out: &mut Vec<EvaluatedEvent>,
) -> Result<()> {
    let start = out.len();
    Evaluator::new(&project).evaluate_notes_events_into(ctx, node_id, step, out)?;
    if out.len() - start > 1 {
        out[start..].sort_by(|a, b| a.offset.total_cmp(&b.offset));
    }
    Ok(())
}

/// Convenience wrapper evaluating a Notes-typed node at one step and returning all sub-step events.
pub fn evaluate_notes_at(project: &Project, node_id: Id, step: i64) -> Result<Vec<EvaluatedEvent>> {
    let mut out = Vec::with_capacity(2);
    evaluate_notes_into(project, node_id, step, &mut out)?;
    Ok(out)
}

/// Evaluate any node to its `NodeValue` at `step` in the project's definition context.
pub fn evaluate_node_at(project: &Project, node_id: Id, step: i64) -> Result<NodeValue> {
    Evaluator::new(&project).evaluate_node(node_id, step)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_music::event::NoteGate;
    use cadence_music::event::Velocity;
    use cadence_model::material::{
        ArpMode, Lane, Node, NodeBody, Placement, TransformOp, ValuePoint, ValueUnit,
    };
    use cadence_sound::mixer::Rack;
    use cadence_music::event::ChordTone;
    use cadence_music::event::Pitch;
    use cadence_music::event::StepChange;
    use cadence_music::event::StepCondition;
    use cadence_sound::control::InstrumentParam;
    use cadence_sound::rack::ModuleParam;
    use cadence_sound::mixer::ValueMode;
    use cadence_sound::rack::RackPatch;

    fn test_project() -> Project {
        let mut p = Project::empty();
        p.bars = cadence_music::tempo::BarCount::new(4).unwrap();
        p.racks
            .push(Rack::voice(10, "Lead", RackPatch::default_synth()));
        p.lanes.push(Lane::new(20, "Lead", 10));
        p
    }

    #[test]
    fn det_hash_is_pure_bounded_and_well_distributed() {
        let mut sum = 0.0_f64;
        for step in -32..96 {
            let a = det_hash(42, 7, step, 0);
            let b = det_hash(42, 7, step, 0);
            assert_eq!(a, b);
            assert!((0.0..1.0).contains(&a));
            sum += f64::from(a);
        }
        let mean = sum / 128.0;
        assert!((0.35..=0.65).contains(&mean), "mean={mean}");
        assert_ne!(det_hash(42, 7, 0, 0), det_hash(43, 7, 0, 0));
        assert_ne!(det_hash(42, 7, 0, 0), det_hash(42, 8, 0, 0));
    }

    #[test]
    fn note_events_support_substep_offsets_chords_probability_retrigger_and_variations() {
        let mut p = test_project();
        let notes_id = 100;
        p.nodes.push(Node::named(
            notes_id,
            "Phrase",
            NodeBody::Notes {
                length_steps: 4,
                events: vec![
                    // Step 0: single note with 4 retriggers inside the slot.
                    NoteEvent::degree(0, 1)
                        .with_gate(NoteGate::new(0.8).unwrap())
                        .with_retrigger(4)
                        .unwrap(),
                    // Step 1: two subdivided events in one slot, first with retrigger=2.
                    NoteEvent::degree(1, 3)
                        .with_offset(0.0)
                        .unwrap()
                        .with_gate(NoteGate::new(0.5).unwrap())
                        .with_retrigger(2)
                        .unwrap(),
                    NoteEvent::degree(1, 5)
                        .with_offset(0.5)
                        .unwrap()
                        .with_gate(NoteGate::new(0.5).unwrap()),
                    // Step 2: chord with probability 0.5 and pass condition 2:2.
                    NoteEvent::degree(2, 1)
                        .with_condition(StepCondition::new(2, 2).unwrap())
                        .with_probability(0.5)
                        .unwrap()
                        .with_chord(vec![
                            ChordTone {
                                pitch: Pitch::degree(3),
                                velocity: Velocity::new(0.75).unwrap(),
                                gate: NoteGate::new(1.0).unwrap(),
                            },
                            ChordTone {
                                pitch: Pitch::degree(5),
                                velocity: Velocity::new(0.7).unwrap(),
                                gate: NoteGate::new(1.0).unwrap(),
                            },
                        ])
                        .unwrap(),
                    // Step 3: probability 0.0 never sounds.
                    NoteEvent::degree(3, 7).with_probability(0.0).unwrap(),
                ],
            },
        ));

        // Step 0 expands retrigger=4 to [0.0, 0.25, 0.5, 0.75].
        let s0 = evaluate_notes_at(&p, notes_id, 0).unwrap();
        assert_eq!(s0.len(), 4);
        for (k, ev) in s0.iter().enumerate() {
            assert!((ev.offset - k as f32 * 0.25).abs() < 1e-5);
            assert!((ev.event.gate.as_f32() - 0.2).abs() < 1e-5);
            assert_eq!(ev.event.retrigger(), 1);
        }

        // Step 1 keeps the first event's retriggers inside [0.0, 0.5) before the 0.5 hit.
        let s1 = evaluate_notes_at(&p, notes_id, 1).unwrap();
        assert_eq!(s1.len(), 3);
        assert!((s1[0].offset - 0.0).abs() < 1e-5);
        assert!((s1[1].offset - 0.25).abs() < 1e-5);
        assert!((s1[2].offset - 0.5).abs() < 1e-5);
        assert_eq!(s1[2].event.pitch, Pitch::degree(5));

        // Step 2 respects pass condition 2:2 (silent on pass 1, deterministic on pass 2).
        assert!(evaluate_notes_at(&p, notes_id, 2).unwrap().is_empty());
        let expected_hit = det_hash(0, notes_id, 6, 0) < 0.5;
        let pass2 = evaluate_notes_at(&p, notes_id, 6).unwrap();
        assert_eq!(!pass2.is_empty(), expected_hit);
        if let Some(hit) = pass2.first() {
            assert_eq!(hit.event.chord().len(), 2);
        }

        // Step 3 with probability 0.0 stays silent.
        assert!(evaluate_notes_at(&p, notes_id, 3).unwrap().is_empty());

        // Variation overrides step 0 with a rest and step 3 with a fresh note.
        let var_id = 101;
        p.nodes.push(Node::named(
            var_id,
            "PhraseVar",
            NodeBody::Variation {
                base: notes_id,
                changes: vec![
                    StepChange::rest(0),
                    StepChange::events(3, vec![NoteEvent::degree(3, 8)]),
                ],
            },
        ));
        assert!(evaluate_notes_at(&p, var_id, 0).unwrap().is_empty());
        assert_eq!(evaluate_notes_at(&p, var_id, 1).unwrap().len(), 3);
        let var_s3 = evaluate_notes_at(&p, var_id, 3).unwrap();
        assert_eq!(var_s3.len(), 1);
        assert_eq!(var_s3[0].event.pitch, Pitch::degree(8));
    }

    #[test]
    fn transform_algebra_velocity_control_bypass_and_compilation_work_end_to_end() {
        let mut p = test_project();
        let mut next_id = 100u64;
        let mut alloc = || {
            let id = next_id;
            next_id += 1;
            id
        };

        // 1. Euclidean(3, 8, 0) -> classic tresillo [T, F, F, T, F, F, T, F]
        let euc_id = alloc();
        p.nodes.push(Node::named(
            euc_id,
            "Tresillo",
            NodeBody::Euclidean {
                pulses: 3,
                steps: 8,
                rotation: 0,
            },
        ));
        let hits: Vec<bool> = (0..8)
            .map(|t| evaluate_node_at(&p, euc_id, t).unwrap().active())
            .collect();
        assert_eq!(hits.iter().filter(|&&h| h).count(), 3);
        assert!(hits[0] && hits[3] && hits[6]);

        // 2. Base 4-step chord node + Arp(UpDown, rate=2)
        let chord_id = alloc();
        p.nodes.push(Node::named(
            chord_id,
            "HeldChord",
            NodeBody::Notes {
                length_steps: 4,
                events: vec![NoteEvent::degree(0, 1)
                    .with_velocity(Velocity::new(0.8).unwrap())
                    .with_gate(NoteGate::new(4.0).unwrap())
                    .with_chord(vec![
                        ChordTone {
                            pitch: Pitch::degree(3),
                            velocity: Velocity::new(0.8).unwrap(),
                            gate: NoteGate::new(4.0).unwrap(),
                        },
                        ChordTone {
                            pitch: Pitch::degree(5),
                            velocity: Velocity::new(0.8).unwrap(),
                            gate: NoteGate::new(4.0).unwrap(),
                        },
                    ])
                    .unwrap()],
            },
        ));
        let arp_id = alloc();
        p.nodes.push(Node::named(
            arp_id,
            "SparkleArp",
            NodeBody::Apply {
                op: TransformOp::Arp {
                    mode: ArpMode::UpDown,
                    rate: 2,
                },
                bypassed: false,
                main: chord_id,
                side: Vec::new(),
            },
        ));
        let arp0 = evaluate_notes_at(&p, arp_id, 0).unwrap();
        assert_eq!(arp0.len(), 2);
        assert!((arp0[0].offset - 0.0).abs() < 1e-5);
        assert!((arp0[1].offset - 0.5).abs() < 1e-5);
        assert_eq!(arp0[0].event.pitch, Pitch::degree(1));
        assert_eq!(arp0[1].event.pitch, Pitch::degree(3));
        let arp1 = evaluate_notes_at(&p, arp_id, 1).unwrap();
        assert_eq!(arp1[0].event.pitch, Pitch::degree(5));
        assert_eq!(arp1[1].event.pitch, Pitch::degree(3));

        // 3. Velocity transform + Bypass toggling
        let vel_id = alloc();
        p.nodes.push(Node::named(
            vel_id,
            "SoftArp",
            NodeBody::Apply {
                op: TransformOp::Velocity { scale: 0.5 },
                bypassed: false,
                main: arp_id,
                side: Vec::new(),
            },
        ));
        let soft = evaluate_notes_at(&p, vel_id, 0).unwrap();
        assert!((soft[0].event.velocity.as_f32() - 0.4).abs() < 1e-5);

        let bypassed_vel_id = alloc();
        p.nodes.push(Node::named(
            bypassed_vel_id,
            "BypassedVel",
            NodeBody::Apply {
                op: TransformOp::Velocity { scale: 0.5 },
                bypassed: true,
                main: arp_id,
                side: Vec::new(),
            },
        ));
        let unsoft = evaluate_notes_at(&p, bypassed_vel_id, 0).unwrap();
        assert!((unsoft[0].event.velocity.as_f32() - 0.8).abs() < 1e-5);

        // 4. Control transform attaches per-note locks resolved against the lane Rack
        let curve_id = alloc();
        p.nodes.push(Node::named(
            curve_id,
            "CutoffRamp",
            NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 4,
                mode: ValueMode::Ramp,
                points: vec![
                    ValuePoint {
                        step: 0,
                        value: 0.25,
                    },
                    ValuePoint {
                        step: 2,
                        value: 0.75,
                    },
                ],
            },
        ));
        let ctrl_id = alloc();
        p.nodes.push(Node::named(
            ctrl_id,
            "LockedArp",
            NodeBody::Apply {
                op: TransformOp::Control {
                    target: "cutoff".into(),
                },
                bypassed: false,
                main: vel_id,
                side: vec![curve_id],
            },
        ));
        let ctrl0 = evaluate_notes_at(&p, ctrl_id, 0).unwrap();
        assert_eq!(ctrl0.len(), 2);
        assert_eq!(ctrl0[0].controls.len(), 1);
        assert_eq!(ctrl0[0].controls[0].0, "cutoff");
        assert!((ctrl0[0].controls[0].1 - 0.25).abs() < 1e-5);
        assert!(ctrl0[1].controls[0].1 > ctrl0[0].controls[0].1);

        // 5. TimeScale, Swing, Ratchet, Shift, Reverse, Chance, Every, RangeFold, Concat, Stack, Shape
        let tri_src = alloc();
        p.nodes.push(Node::named(
            tri_src,
            "ThreeNotes",
            NodeBody::Notes {
                length_steps: 3,
                events: vec![
                    NoteEvent::degree(0, 1).with_gate(NoteGate::new(1.0).unwrap()),
                    NoteEvent::degree(1, 2).with_gate(NoteGate::new(1.0).unwrap()),
                    NoteEvent::degree(2, 3).with_gate(NoteGate::new(1.0).unwrap()),
                ],
            },
        ));
        let tri_id = alloc();
        p.nodes.push(Node::named(
            tri_id,
            "Triplets",
            NodeBody::Apply {
                op: TransformOp::TimeScale { num: 3, den: 2 },
                bypassed: false,
                main: tri_src,
                side: Vec::new(),
            },
        ));
        let t0 = evaluate_notes_at(&p, tri_id, 0).unwrap();
        let t1 = evaluate_notes_at(&p, tri_id, 1).unwrap();
        assert_eq!(t0.len() + t1.len(), 3);
        assert!((t0[1].offset - (2.0 / 3.0)).abs() < 1e-3);

        let swing_id = alloc();
        p.nodes.push(Node::named(
            swing_id,
            "Swung",
            NodeBody::Apply {
                op: TransformOp::Swing { amount: 0.25 },
                bypassed: false,
                main: tri_src,
                side: Vec::new(),
            },
        ));
        assert!((evaluate_notes_at(&p, swing_id, 0).unwrap()[0].offset - 0.0).abs() < 1e-5);
        assert!((evaluate_notes_at(&p, swing_id, 1).unwrap()[0].offset - 0.25).abs() < 1e-5);

        let rev_id = alloc();
        p.nodes.push(Node::named(
            rev_id,
            "Reversed",
            NodeBody::Apply {
                op: TransformOp::Reverse,
                bypassed: false,
                main: tri_src,
                side: Vec::new(),
            },
        ));
        assert_eq!(
            evaluate_notes_at(&p, rev_id, 0).unwrap()[0].event.pitch,
            Pitch::degree(3)
        );
        assert_eq!(
            evaluate_notes_at(&p, rev_id, 2).unwrap()[0].event.pitch,
            Pitch::degree(1)
        );

        let concat_id = alloc();
        p.nodes.push(Node::named(
            concat_id,
            "ConcatAB",
            NodeBody::Apply {
                op: TransformOp::Concat,
                bypassed: false,
                main: tri_src,
                side: vec![rev_id],
            },
        ));
        assert_eq!(p.node_period(concat_id).unwrap(), 6);
        assert_eq!(
            evaluate_notes_at(&p, concat_id, 3).unwrap()[0].event.pitch,
            Pitch::degree(3)
        );

        let stack_id = alloc();
        p.nodes.push(Node::named(
            stack_id,
            "Stacked",
            NodeBody::Apply {
                op: TransformOp::Stack,
                bypassed: false,
                main: tri_src,
                side: vec![rev_id],
            },
        ));
        assert_eq!(evaluate_notes_at(&p, stack_id, 0).unwrap().len(), 2);

        // Compile `ctrl_id` on lane 20 and verify sub-step Arp offsets + resolved cutoff locks.
        p.lanes[0]
            .placements
            .push(Placement::new(alloc(), ctrl_id, 0, 16));
        let score = p.compile().unwrap();
        let step0_events = score.step_events(0);
        assert_eq!(step0_events.len(), 2);
        assert!((step0_events[1].offset - 0.5).abs() < 1e-4);
        assert_eq!(step0_events[0].lane_id, Some(20));
        let locks0 = score.event_locks(&step0_events[0]);
        assert_eq!(locks0.len(), 1);
        assert_eq!(
            locks0[0].target,
            InstrumentParam::Module {
                zone: 1,
                module: 2,
                param: ModuleParam::Cutoff,
            }
        );
        assert!((locks0[0].value - 0.25).abs() < 1e-5);
    }
}
