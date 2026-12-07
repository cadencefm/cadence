//! Acid electro `Notes`, `Euclidean`, `Transform` chains (`Every`, `Stack`, `Mask`, `Shape`,
//! `Swing`, `Ratchet`, `Follow`, `Fold`, `Lock`), and rhythmic `Pad Gate Groove` for
//! **"Iron Circuit"** (132 BPM · A natural minor, root `A2 = MIDI 45`).

use super::synths::IronSynths;
use anyhow::Result;
use cadence_core::graph::{
    ChordVoicing, CurveClock, CurveDomain, CurvePoint, CurveSpec, EuclidSpec, InPort, NodeBody,
    NodeId, NoteSpan, NotesSpec, OutPort, ParamTarget, PhraseClock, PitchSpec, ProjectGraph,
    SegmentShape, TransformOp, WirePayload,
};
use cadence_core::rack::{drum_midi, FilterModule};

#[derive(Clone, Copy, Debug)]
pub struct IronPatterns {
    pub pad_gate_groove: NodeId,
    pub kick_808: NodeId,
    pub kick_808_end: NodeId,
    pub perc_808_boot: NodeId,
    pub perc_808_groove: NodeId,
    pub perc_808_overload: NodeId,
    pub perc_808_drop: NodeId,
    pub kit_909_drop_crash: NodeId,
    pub kit_909_groove: NodeId,
    pub kit_909_overload: NodeId,
    pub kit_909_tick: NodeId,
    pub kit_909_riser: NodeId,
    pub kit_909_fin: NodeId,
    pub fold_teaser: NodeId,
    pub fold_main: NodeId,
    pub acid_line: NodeId,
    pub acid_overload: NodeId,
    pub acid_fin: NodeId,
    pub stab_dub: NodeId,
    pub stab_drive: NodeId,
    pub stab_fin: NodeId,
    pub gate_pad_chords: NodeId,
}

fn deg_span(step: u16, degree: i8, vel: f32, gate: f32) -> NoteSpan {
    let pitch = if degree == 0 {
        // Scale degree 0 (7th degree one octave below root) in 1-based PitchSpec::Degree
        PitchSpec::Degree {
            degree: 7,
            accidental: 0,
            octave: -1,
            chord: ChordVoicing::Single,
        }
    } else {
        PitchSpec::degree(degree)
    };
    NoteSpan::at_step(step, pitch)
        .with_velocity(vel)
        .with_gate_steps(gate)
}

fn chord_span(step: u16, root_deg: i8, chord: ChordVoicing, vel: f32, gate: f32) -> NoteSpan {
    NoteSpan::at_step(
        step,
        PitchSpec::Degree {
            degree: root_deg,
            accidental: 0,
            octave: 0,
            chord,
        },
    )
    .with_velocity(vel)
    .with_gate_steps(gate)
}

fn drum_span(step: u16, midi: u8, vel: f32) -> NoteSpan {
    NoteSpan::at_step(step, PitchSpec::Midi(midi))
        .with_velocity(vel)
        .with_gate_steps(0.75)
}

fn drum_span_gate(step: u16, midi: u8, vel: f32, gate: f32) -> NoteSpan {
    NoteSpan::at_step(step, PitchSpec::Midi(midi))
        .with_velocity(vel)
        .with_gate_steps(gate)
}

fn rhythm_mask_node(g: &mut ProjectGraph, name: &str, pattern: &str) -> Result<NodeId> {
    let events: Vec<NoteSpan> = pattern
        .chars()
        .filter(|c| !c.is_whitespace())
        .enumerate()
        .filter(|&(_, c)| matches!(c, 'x' | 'X' | '1'))
        .map(|(s, _)| {
            NoteSpan::at_step(s as u16, PitchSpec::Trigger)
                .with_velocity(1.0)
                .with_gate_steps(0.9)
        })
        .collect();
    g.insert_node(
        name,
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events,
        }),
    )
}

fn pipe_main(g: &mut ProjectGraph, src: NodeId, dst: NodeId) -> Result<()> {
    g.connect_wire(
        (src, OutPort::Out),
        (dst, InPort::MainIn),
        WirePayload::events_default(),
    )?;
    Ok(())
}

fn pipe_side_ev(g: &mut ProjectGraph, src: NodeId, dst: NodeId) -> Result<()> {
    g.connect_wire(
        (src, OutPort::Out),
        (dst, InPort::SideIn),
        WirePayload::events_default(),
    )?;
    Ok(())
}

fn pipe_side_ctl(g: &mut ProjectGraph, src: NodeId, dst: NodeId) -> Result<()> {
    g.connect_wire(
        (src, OutPort::Out),
        (dst, InPort::SideIn),
        WirePayload::signal_default(),
    )?;
    Ok(())
}

fn stack_two(g: &mut ProjectGraph, name: &str, main: NodeId, side: NodeId) -> Result<NodeId> {
    let st = g.insert_node(name, NodeBody::Transform(TransformOp::Stack))?;
    pipe_main(g, main, st)?;
    pipe_side_ev(g, side, st)?;
    Ok(st)
}

fn every_alt(
    g: &mut ProjectGraph,
    name: &str,
    period: u8,
    main: NodeId,
    alt: NodeId,
) -> Result<NodeId> {
    let ev = g.insert_node(
        name,
        NodeBody::Transform(TransformOp::Every {
            period,
            cycle_hit: period,
            op: Box::new(TransformOp::Reverse),
        }),
    )?;
    pipe_main(g, main, ev)?;
    pipe_side_ev(g, alt, ev)?;
    Ok(ev)
}

fn norm_cutoff(g: &ProjectGraph, flt: NodeId, hz: f32) -> f32 {
    g.node(flt)
        .and_then(|n| n.body.param_spec(FilterModule::PARAM_CUTOFF))
        .map_or(0.5, |s| s.normalize(hz))
}

pub fn build_all_patterns(g: &mut ProjectGraph, synths: &IronSynths) -> Result<IronPatterns> {
    // 1. Custom 16-step rhythmic FilterEnv trigger groove for `Pad Gate` insert
    const GATE_VELS: [f32; 16] = [
        1.0, 0.0, 0.72, 0.92, 0.0, 0.68, 1.0, 0.0, 0.80, 0.0, 0.95, 0.62, 0.0, 0.86, 0.70, 0.0,
    ];
    let pad_gate_groove = g.insert_node(
        "Pad Gate Groove",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: GATE_VELS
                .iter()
                .enumerate()
                .filter(|(_, &v)| v > 0.0)
                .map(|(s, &v)| {
                    NoteSpan::at_step(s as u16, PitchSpec::Trigger)
                        .with_velocity(v)
                        .with_gate_steps(0.5)
                })
                .collect(),
        }),
    )?;

    // 2. Master 4-bar A-minor electro harmony: Am (0) -> F (-2) -> G (-1) -> E (-3)
    let harmony = g.insert_node(
        "Circuit Harmony",
        NodeBody::Curve(CurveSpec {
            length_steps: 64,
            clock: CurveClock::Song,
            domain: CurveDomain::Degrees,
            points: vec![
                CurvePoint {
                    step_pos: 0.0,
                    value: 0.0,
                    shape: SegmentShape::Hold,
                },
                CurvePoint {
                    step_pos: 32.0,
                    value: -2.0,
                    shape: SegmentShape::Hold,
                },
                CurvePoint {
                    step_pos: 48.0,
                    value: -1.0,
                    shape: SegmentShape::Hold,
                },
                CurvePoint {
                    step_pos: 56.0,
                    value: -3.0,
                    shape: SegmentShape::Hold,
                },
            ],
            seed: None,
        }),
    )?;

    // 3. TR-808 Kick (Lane 1 — drives `808 Kick` sampler & `Synths` sidechain duck!)
    let kick_main = g.insert_node(
        "808 Kick Main",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: vec![
                drum_span(0, drum_midi::BD, 1.0),
                drum_span(6, drum_midi::BD, 0.92),
                drum_span(10, drum_midi::BD, 0.98),
            ],
        }),
    )?;
    let kick_turn = g.insert_node(
        "808 Kick Turn",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: vec![
                drum_span(0, drum_midi::BD, 1.0),
                drum_span(6, drum_midi::BD, 0.92),
                drum_span(10, drum_midi::BD, 0.96),
                drum_span(14, drum_midi::BD, 0.86),
            ],
        }),
    )?;
    let kick_808 = every_alt(g, "808 Kick Groove", 4, kick_main, kick_turn)?;
    synths.kick_808.wire_events(g, kick_808)?;

    let kick_end_raw = g.insert_node(
        "808 Kick Fin Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: vec![drum_span(0, drum_midi::BD, 0.96)],
        }),
    )?;
    let kick_808_end = g.insert_node(
        "808 Kick Fin",
        NodeBody::Transform(TransformOp::Velocity { scale: 0.96 }),
    )?;
    pipe_main(g, kick_end_raw, kick_808_end)?;
    synths.kick_808.wire_events(g, kick_808_end)?;

    // 4. TR-808 Perc (Lane 2 — backbeat, ratchet fills, swung congas, Euclidean cowbell, CP lock)
    let snare_clap_808 = g.insert_node(
        "808 Snare Clap",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: vec![
                drum_span(4, drum_midi::SD, 0.94),
                drum_span(4, drum_midi::CP, 0.82),
                drum_span(12, drum_midi::SD, 0.98),
                drum_span(12, drum_midi::CP, 0.88),
            ],
        }),
    )?;
    let fill_hit_808 = g.insert_node(
        "808 Fill Hit",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: vec![drum_span(15, drum_midi::SD, 0.78)],
        }),
    )?;
    let fill_ratchet_808 = g.insert_node(
        "808 Fill Ratchet",
        NodeBody::Transform(TransformOp::Ratchet {
            count: 2,
            decay: 0.0,
        }),
    )?;
    pipe_main(g, fill_hit_808, fill_ratchet_808)?;
    let backbeat_fill_808 = stack_two(g, "808 Backbeat Fill", snare_clap_808, fill_ratchet_808)?;
    let snare_every4_808 = every_alt(g, "808 Snare Every4", 4, snare_clap_808, backbeat_fill_808)?;

    let boot_hats_808 = g.insert_node(
        "808 Boot Hats",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: [
                (2, drum_midi::CH, 0.72),
                (3, drum_midi::CH, 0.56),
                (5, drum_midi::CH, 0.62),
                (7, drum_midi::OH, 0.76),
                (8, drum_midi::CH, 0.78),
                (9, drum_midi::CH, 0.58),
                (11, drum_midi::CH, 0.68),
                (13, drum_midi::CH, 0.60),
                (15, drum_midi::MA, 0.64),
            ]
            .into_iter()
            .map(|(s, midi, vel)| drum_span(s, midi, vel))
            .collect(),
        }),
    )?;

    let conga_notes_808 = g.insert_node(
        "808 Conga Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: vec![
                drum_span_gate(2, drum_midi::LC, 0.80, 0.85),
                drum_span_gate(5, drum_midi::MC, 0.80, 0.85),
                drum_span_gate(7, drum_midi::RS, 0.80, 0.85),
                drum_span_gate(8, drum_midi::HC, 0.98, 0.85),
                drum_span_gate(11, drum_midi::LC, 0.80, 0.85),
                drum_span_gate(13, drum_midi::CL, 0.80, 0.85),
                drum_span_gate(15, drum_midi::MC, 0.80, 0.85),
            ],
        }),
    )?;
    let conga_swing_808 = g.insert_node(
        "808 Conga Swing",
        NodeBody::Transform(TransformOp::Swing { amount: 0.14 }),
    )?;
    pipe_main(g, conga_notes_808, conga_swing_808)?;

    let cb_euc_808 = g.insert_node(
        "808 Cowbell Euclid",
        NodeBody::Euclidean(EuclidSpec {
            pulses: 5,
            steps: 16,
            rotate: 1,
            pitch: PitchSpec::Midi(drum_midi::CB_OR_CR),
            velocity: 0.80,
            accent: 0.0,
            gate: 0.75,
            clock: PhraseClock::Song,
        }),
    )?;
    let non_kick_mask = rhythm_mask_node(g, "Non-Kick Mask", ".xxx xx.x xx.x xx.x")?;
    let cb_masked_808 = g.insert_node("808 Cowbell", NodeBody::Transform(TransformOp::Mask))?;
    pipe_main(g, cb_euc_808, cb_masked_808)?;
    pipe_side_ev(g, non_kick_mask, cb_masked_808)?;

    // Per-hit CP Filter Cutoff lock curve (32 steps, 3200 -> 15000 -> 4200 Hz)
    let cp_cutoff_curve = g.insert_node(
        "808 CP Filter",
        NodeBody::Curve(CurveSpec {
            length_steps: 32,
            clock: CurveClock::Song,
            domain: CurveDomain::Unipolar,
            points: vec![
                CurvePoint {
                    step_pos: 0.0,
                    value: norm_cutoff(g, synths.tr808.cp.filter, 3_200.0),
                    shape: SegmentShape::Linear,
                },
                CurvePoint {
                    step_pos: 16.0,
                    value: norm_cutoff(g, synths.tr808.cp.filter, 15_000.0),
                    shape: SegmentShape::Linear,
                },
                CurvePoint {
                    step_pos: 31.0,
                    value: norm_cutoff(g, synths.tr808.cp.filter, 4_200.0),
                    shape: SegmentShape::Linear,
                },
            ],
            seed: None,
        }),
    )?;
    let cp_lock_target = ParamTarget::node(synths.tr808.cp.filter, FilterModule::PARAM_CUTOFF);

    let wrap_808 =
        |g: &mut ProjectGraph, src: NodeId, name: &str, vel_scale: f32| -> Result<NodeId> {
            let base = if (vel_scale - 1.0).abs() > 1e-4 {
                let v = g.insert_node(
                    format!("{name} Vel"),
                    NodeBody::Transform(TransformOp::Velocity { scale: vel_scale }),
                )?;
                pipe_main(g, src, v)?;
                v
            } else {
                src
            };
            let locked = g.insert_node(
                name,
                NodeBody::Transform(TransformOp::Lock {
                    target: cp_lock_target,
                }),
            )?;
            pipe_main(g, base, locked)?;
            pipe_side_ctl(g, cp_cutoff_curve, locked)?;
            synths.tr808.wire_events(g, locked)?;
            Ok(locked)
        };

    let boot_raw_808 = stack_two(g, "808 Boot Stack", snare_every4_808, boot_hats_808)?;
    let perc_808_boot = wrap_808(g, boot_raw_808, "808 Boot Break", 0.96)?;

    let perc_raw_808 = stack_two(g, "808 Perc Stack", snare_every4_808, conga_swing_808)?;
    let perc_808_groove = wrap_808(g, perc_raw_808, "808 Perc Groove", 0.96)?;

    let overload_raw_808 = stack_two(g, "808 Overload Stack", perc_raw_808, cb_masked_808)?;
    let perc_808_overload = wrap_808(g, overload_raw_808, "808 Overload", 1.0)?;

    let drop_notes_808 = g.insert_node(
        "808 Drop Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: vec![
                drum_span_gate(0, drum_midi::LC, 0.80, 0.85),
                drum_span_gate(2, drum_midi::CB_OR_CR, 0.80, 0.85),
                drum_span_gate(3, drum_midi::CL, 0.80, 0.85),
                drum_span_gate(5, drum_midi::MC, 0.80, 0.85),
                drum_span_gate(6, drum_midi::CB_OR_CR, 0.80, 0.85),
                drum_span_gate(8, drum_midi::HC, 0.98, 0.85),
                drum_span_gate(9, drum_midi::MA, 0.80, 0.85),
                drum_span_gate(10, drum_midi::LC, 0.80, 0.85),
                drum_span_gate(12, drum_midi::CL, 0.80, 0.85),
                drum_span_gate(13, drum_midi::CB_OR_CR, 0.80, 0.85),
                drum_span_gate(14, drum_midi::MC, 0.80, 0.85),
            ],
        }),
    )?;
    let drop_swung_808 = g.insert_node(
        "808 Drop Swing",
        NodeBody::Transform(TransformOp::Swing { amount: 0.14 }),
    )?;
    pipe_main(g, drop_notes_808, drop_swung_808)?;
    let perc_808_drop = wrap_808(g, drop_swung_808, "808 Voltage Drop", 1.0)?;

    // 5. TR-909 Crisp Top Kit (Lane 3)
    let hats_base_909 = g.insert_node(
        "909 Hats Base",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: (0..16_u16)
                .map(|s| match s {
                    2 => drum_span(s, drum_midi::OH, 0.84),
                    10 => drum_span(s, drum_midi::OH, 0.88),
                    14 => drum_span(s, drum_midi::OH, 0.82),
                    _ => drum_span(s, drum_midi::CH, 0.80),
                })
                .collect(),
        }),
    )?;
    let hat_vel_909 = g.insert_node(
        "909 Hat Vel Shape",
        NodeBody::Curve(CurveSpec {
            length_steps: 16,
            clock: CurveClock::Song,
            domain: CurveDomain::Unipolar,
            points: [
                (0_u16, 0.78),
                (1, 0.44),
                (2, 0.86),
                (3, 0.52),
                (4, 0.72),
                (5, 0.42),
                (6, 0.82),
                (7, 0.48),
                (8, 0.76),
                (9, 0.44),
                (10, 0.90),
                (11, 0.54),
                (12, 0.74),
                (13, 0.46),
                (14, 0.84),
                (15, 0.56),
            ]
            .into_iter()
            .map(|(s, v)| CurvePoint {
                step_pos: f32::from(s),
                value: v,
                shape: SegmentShape::Hold,
            })
            .collect(),
            seed: None,
        }),
    )?;
    let hats_shaped_909 =
        g.insert_node("909 Hats Shaped", NodeBody::Transform(TransformOp::Shape))?;
    pipe_main(g, hats_base_909, hats_shaped_909)?;
    pipe_side_ctl(g, hat_vel_909, hats_shaped_909)?;
    let hats_swung_909 = g.insert_node(
        "909 Hats Groove",
        NodeBody::Transform(TransformOp::Swing { amount: 0.14 }),
    )?;
    pipe_main(g, hats_shaped_909, hats_swung_909)?;

    let snare_909 = g.insert_node(
        "909 Snare Base",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: vec![
                drum_span(4, drum_midi::SD, 0.72),
                drum_span(9, drum_midi::RS, 0.56),
                drum_span(12, drum_midi::SD, 0.76),
            ],
        }),
    )?;
    let fill_909 = g.insert_node(
        "909 Snare Fill",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: vec![
                drum_span(4, drum_midi::SD, 0.74),
                drum_span(12, drum_midi::SD, 0.82),
                drum_span(12, drum_midi::CP, 0.70),
                drum_span(13, drum_midi::HT, 0.72),
                drum_span(14, drum_midi::MT, 0.78),
                drum_span(15, drum_midi::LT, 0.82),
            ],
        }),
    )?;
    let snare_every4_909 = every_alt(g, "909 Snare Every4", 4, snare_909, fill_909)?;
    let circuit_groove_909 = stack_two(g, "909 Circuit Groove", hats_swung_909, snare_every4_909)?;

    let kit_909_groove = g.insert_node(
        "909 Groove",
        NodeBody::Transform(TransformOp::Velocity { scale: 0.94 }),
    )?;
    pipe_main(g, circuit_groove_909, kit_909_groove)?;
    synths.tr909.wire_events(g, kit_909_groove)?;

    let ride_909 = g.insert_node(
        "909 Ride Euclid",
        NodeBody::Euclidean(EuclidSpec {
            pulses: 7,
            steps: 16,
            rotate: 0,
            pitch: PitchSpec::Midi(drum_midi::CY_OR_RD),
            velocity: 0.72,
            accent: 0.0,
            gate: 0.75,
            clock: PhraseClock::Song,
        }),
    )?;
    let overload_stack_909 = stack_two(g, "909 Overload Stack", circuit_groove_909, ride_909)?;
    let kit_909_overload = g.insert_node(
        "909 Overload",
        NodeBody::Transform(TransformOp::Velocity { scale: 0.98 }),
    )?;
    pipe_main(g, overload_stack_909, kit_909_overload)?;
    synths.tr909.wire_events(g, kit_909_overload)?;

    let crash_hit_909 = g.insert_node(
        "909 Crash",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: vec![drum_span(0, drum_midi::CB_OR_CR, 0.86)],
        }),
    )?;
    let drop_crash_stack = stack_two(g, "909 Drop Crash Stack", crash_hit_909, circuit_groove_909)?;
    let kit_909_drop_crash = g.insert_node(
        "909 Drop Crash",
        NodeBody::Transform(TransformOp::Velocity { scale: 0.96 }),
    )?;
    pipe_main(g, drop_crash_stack, kit_909_drop_crash)?;
    synths.tr909.wire_events(g, kit_909_drop_crash)?;

    let kit_909_fin = g.insert_node(
        "909 Crash Fin",
        NodeBody::Transform(TransformOp::Velocity { scale: 0.82 }),
    )?;
    pipe_main(g, crash_hit_909, kit_909_fin)?;
    synths.tr909.wire_events(g, kit_909_fin)?;

    let tick_raw_909 = g.insert_node(
        "909 Tick Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: [
                (0, drum_midi::CH, 0.56),
                (4, drum_midi::CH, 0.48),
                (8, drum_midi::CH, 0.56),
                (10, drum_midi::OH, 0.62),
                (12, drum_midi::CH, 0.48),
                (14, drum_midi::CH, 0.52),
            ]
            .into_iter()
            .map(|(s, midi, v)| drum_span(s, midi, v))
            .collect(),
        }),
    )?;
    let kit_909_tick = g.insert_node(
        "909 Breakdown Tick",
        NodeBody::Transform(TransformOp::Velocity { scale: 0.80 }),
    )?;
    pipe_main(g, tick_raw_909, kit_909_tick)?;
    synths.tr909.wire_events(g, kit_909_tick)?;

    let riser_seed_909 = g.insert_node(
        "909 Riser Seed",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: [0_u16, 2, 4, 6, 8, 9, 10, 11, 12, 13, 14, 15]
                .into_iter()
                .map(|s| {
                    let vel = 0.45 + (f32::from(s) / 15.0) * 0.52;
                    drum_span(s, drum_midi::SD, vel)
                })
                .collect(),
        }),
    )?;
    let riser_ratchet_909 = g.insert_node(
        "909 Riser Ratchet",
        NodeBody::Transform(TransformOp::Ratchet {
            count: 2,
            decay: 0.0,
        }),
    )?;
    pipe_main(g, riser_seed_909, riser_ratchet_909)?;
    let kit_909_riser = g.insert_node(
        "909 Snare Roll",
        NodeBody::Transform(TransformOp::Velocity { scale: 0.92 }),
    )?;
    pipe_main(g, riser_ratchet_909, kit_909_riser)?;
    synths.tr909.wire_events(g, kit_909_riser)?;

    // 6. Fold Bass (Lane 4: 2-bar West-Coast Electro Funk -> Follow + Fold(33..45))
    let fold_cell = g.insert_node(
        "Fold Bass Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 2,
            clock: PhraseClock::Song,
            events: vec![
                // Bar 1
                deg_span(0, 1, 0.88, 1.5),
                deg_span(3, 1, 0.78, 1.4),
                deg_span(6, 3, 0.86, 1.2),
                deg_span(8, 1, 0.82, 1.4),
                deg_span(11, 0, 0.80, 1.2),
                deg_span(14, 5, 0.90, 1.5),
                // Bar 2
                deg_span(16, 1, 0.88, 1.5),
                deg_span(19, 1, 0.76, 1.4),
                deg_span(22, 4, 0.86, 1.2),
                deg_span(24, 3, 0.84, 1.2),
                deg_span(26, 1, 0.90, 1.5),
                deg_span(28, 0, 0.78, 1.2),
                deg_span(30, 1, 0.86, 1.3),
            ],
        }),
    )?;
    let fold_harm = g.insert_node(
        "Fold Follow",
        NodeBody::Transform(TransformOp::Follow { voice_lead: false }),
    )?;
    pipe_main(g, fold_cell, fold_harm)?;
    pipe_side_ctl(g, harmony, fold_harm)?;
    let fold_groove = g.insert_node(
        "Fold Bass Groove",
        NodeBody::Transform(TransformOp::Fold {
            low_midi: 33,
            high_midi: 45,
        }),
    )?;
    pipe_main(g, fold_harm, fold_groove)?;

    let fold_main = g.insert_node(
        "Fold Bass",
        NodeBody::Transform(TransformOp::Velocity { scale: 0.96 }),
    )?;
    pipe_main(g, fold_groove, fold_main)?;
    synths.fold_bass.wire_events(g, fold_main)?;

    let fold_teaser_mask = rhythm_mask_node(g, "Fold Teaser Mask", "x..x ..x. .... ....")?;
    let fold_teaser_raw = g.insert_node(
        "Fold Teaser Mask Op",
        NodeBody::Transform(TransformOp::Mask),
    )?;
    pipe_main(g, fold_groove, fold_teaser_raw)?;
    pipe_side_ev(g, fold_teaser_mask, fold_teaser_raw)?;
    let fold_teaser = g.insert_node(
        "Fold Bass Teaser",
        NodeBody::Transform(TransformOp::Velocity { scale: 0.86 }),
    )?;
    pipe_main(g, fold_teaser_raw, fold_teaser)?;
    synths.fold_bass.wire_events(g, fold_teaser)?;

    // 7. Acid 303 (Lane 5: native vel > 0.85 accents + overlapping gate mono legato glides!)
    let acid_main_cell = g.insert_node(
        "Acid 303 Main",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: vec![
                deg_span(0, 1, 0.96, 0.65),
                deg_span(1, 1, 0.70, 0.55),
                deg_span(2, 8, 0.96, 1.35),
                deg_span(3, 7, 0.72, 0.65),
                deg_span(5, 5, 0.74, 0.60),
                deg_span(6, 3, 0.96, 1.35),
                deg_span(7, 4, 0.72, 0.65),
                deg_span(8, 1, 0.76, 0.60),
                deg_span(10, 0, 0.95, 0.65),
                deg_span(11, 1, 0.72, 1.30),
                deg_span(12, 3, 0.75, 0.65),
                deg_span(13, 5, 0.98, 0.60),
                deg_span(14, 7, 0.74, 1.35),
                deg_span(15, 5, 0.70, 0.55),
            ],
        }),
    )?;
    let acid_var_cell = g.insert_node(
        "Acid 303 Var",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: vec![
                deg_span(0, 1, 0.96, 0.65),
                deg_span(2, 8, 0.96, 1.35),
                deg_span(3, 10, 0.76, 0.65),
                deg_span(5, 8, 0.74, 0.60),
                deg_span(6, 6, 0.96, 1.35),
                deg_span(7, 5, 0.74, 0.65),
                deg_span(8, 4, 0.76, 0.60),
                deg_span(10, 5, 0.96, 1.30),
                deg_span(11, 7, 0.74, 0.65),
                deg_span(12, 8, 0.98, 1.35),
                deg_span(13, 7, 0.74, 0.60),
                deg_span(14, 5, 0.95, 0.65),
                deg_span(15, 3, 0.70, 0.55),
            ],
        }),
    )?;
    let acid_line = every_alt(g, "Acid 303 Line", 4, acid_main_cell, acid_var_cell)?;
    synths.acid_303.wire_events(g, acid_line)?;

    let acid_peak_cell = g.insert_node(
        "Acid 303 Peak Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: vec![
                deg_span(0, 1, 0.98, 0.65),
                deg_span(1, 8, 0.72, 0.55),
                deg_span(2, 10, 0.98, 1.35),
                deg_span(3, 8, 0.74, 0.65),
                deg_span(5, 5, 0.76, 0.60),
                deg_span(6, 7, 0.96, 1.35),
                deg_span(7, 8, 0.74, 0.65),
                deg_span(8, 3, 0.76, 0.60),
                deg_span(10, 5, 0.96, 1.35),
                deg_span(11, 7, 0.74, 0.65),
                deg_span(12, 8, 0.76, 0.60),
                deg_span(13, 12, 0.98, 1.35),
                deg_span(14, 10, 0.74, 0.65),
                deg_span(15, 8, 0.70, 0.55),
            ],
        }),
    )?;
    let acid_overload = every_alt(g, "Acid 303 Overload", 2, acid_line, acid_peak_cell)?;
    synths.acid_303.wire_events(g, acid_overload)?;

    let acid_fin = g.insert_node(
        "Acid 303 Fin",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: vec![deg_span(0, 1, 0.98, 2.5)],
        }),
    )?;
    synths.acid_303.wire_events(g, acid_fin)?;

    // 8. Electro Stab (Lane 6: brass-pad.wav -> Follow + Mask)
    let stab_chord = g.insert_node(
        "Stab Chord Stream",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: (0..16_u16)
                .map(|s| chord_span(s, 8, ChordVoicing::Seventh, 0.86, 1.8))
                .collect(),
        }),
    )?;
    let stab_harm = g.insert_node(
        "Stab Progression",
        NodeBody::Transform(TransformOp::Follow { voice_lead: false }),
    )?;
    pipe_main(g, stab_chord, stab_harm)?;
    pipe_side_ctl(g, harmony, stab_harm)?;

    let stab_sparse_mask = rhythm_mask_node(g, "Stab Dub Mask", "x... .... ...x ....")?;
    let stab_sparse_raw =
        g.insert_node("Stab Dub Mask Op", NodeBody::Transform(TransformOp::Mask))?;
    pipe_main(g, stab_harm, stab_sparse_raw)?;
    pipe_side_ev(g, stab_sparse_mask, stab_sparse_raw)?;
    let stab_dub = g.insert_node(
        "Electro Stab Dub",
        NodeBody::Transform(TransformOp::Velocity { scale: 0.84 }),
    )?;
    pipe_main(g, stab_sparse_raw, stab_dub)?;
    synths.electro_stab.wire_events(g, stab_dub)?;

    let stab_drive_mask = rhythm_mask_node(g, "Stab Drive Mask", "x... ..x. ...x ..x.")?;
    let stab_drive_raw =
        g.insert_node("Stab Drive Mask Op", NodeBody::Transform(TransformOp::Mask))?;
    pipe_main(g, stab_harm, stab_drive_raw)?;
    pipe_side_ev(g, stab_drive_mask, stab_drive_raw)?;
    let stab_drive = g.insert_node(
        "Electro Stab Drive",
        NodeBody::Transform(TransformOp::Velocity { scale: 0.90 }),
    )?;
    pipe_main(g, stab_drive_raw, stab_drive)?;
    synths.electro_stab.wire_events(g, stab_drive)?;

    let stab_fin_raw = g.insert_node(
        "Stab Fin Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: vec![chord_span(0, 8, ChordVoicing::Seventh, 0.88, 3.0)],
        }),
    )?;
    let stab_fin = g.insert_node(
        "Electro Stab Fin",
        NodeBody::Transform(TransformOp::Velocity { scale: 0.86 }),
    )?;
    pipe_main(g, stab_fin_raw, stab_fin)?;
    synths.electro_stab.wire_events(g, stab_fin)?;

    // 9. Gate Pad (Lane 7: Am9 progression -> Follow -> Velocity(0.84))
    let pad_cell = g.insert_node(
        "Gate Pad Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            clock: PhraseClock::Song,
            events: vec![chord_span(0, 8, ChordVoicing::Ninth, 0.80, 15.6)],
        }),
    )?;
    let pad_follow = g.insert_node(
        "Gate Pad Follow",
        NodeBody::Transform(TransformOp::Follow { voice_lead: false }),
    )?;
    pipe_main(g, pad_cell, pad_follow)?;
    pipe_side_ctl(g, harmony, pad_follow)?;
    let gate_pad_chords = g.insert_node(
        "Gate Pad Chords",
        NodeBody::Transform(TransformOp::Velocity { scale: 0.84 }),
    )?;
    pipe_main(g, pad_follow, gate_pad_chords)?;
    synths.gate_pad.wire_events(g, gate_pad_chords)?;

    Ok(IronPatterns {
        pad_gate_groove,
        kick_808,
        kick_808_end,
        perc_808_boot,
        perc_808_groove,
        perc_808_overload,
        perc_808_drop,
        kit_909_drop_crash,
        kit_909_groove,
        kit_909_overload,
        kit_909_tick,
        kit_909_riser,
        kit_909_fin,
        fold_teaser,
        fold_main,
        acid_line,
        acid_overload,
        acid_fin,
        stab_dub,
        stab_drive,
        stab_fin,
        gate_pad_chords,
    })
}
