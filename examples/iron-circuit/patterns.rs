//! Acid electro `Events` cells, `Transform` chains, `Euclidean` percussion, `Ratchet` rolls,
//! per-hit `locks`, and modulation `Curve`s for **"Iron Circuit"** (132 BPM · A natural minor).

use super::synths::{IronSynths, FILTER_CUTOFF, SAMPLER_COARSE};
use anyhow::Result;
use cadence_core::graph::{
    ChordVoicing, CurveClock, CurveDomain, CurvePoint, CurveSpec, EuclidSpec, InPort, NodeBody,
    NodeId, NoteSpan, NotesSpec, OutPort, ParamTarget, PitchSpec, ProjectGraph, SegmentShape,
    TransformOp, WirePayload,
};
use cadence_core::rack::drum_midi;

#[derive(Clone, Copy, Debug)]
pub struct IronPatterns {
    pub harmony: NodeId,
    pub electro_kick: NodeId,
    pub overload_kick: NodeId,
    pub drop_pulse_kick: NodeId,
    pub groove_808: NodeId,
    pub tuned_congas: NodeId,
    pub cowbell_euclid: NodeId,
    pub groove_909: NodeId,
    pub ride_euclid: NodeId,
    pub snare_roll_909: NodeId,
    pub tom_turnaround: NodeId,
    pub acid_tease: NodeId,
    pub acid_main: NodeId,
    pub acid_overload: NodeId,
    pub fold_tease: NodeId,
    pub fold_groove: NodeId,
    pub electro_stabs: NodeId,
    pub gate_pad_chords: NodeId,
    pub pad_gate_curve: NodeId,
    pub oh_sweep_curve: NodeId,
}

fn deg_span(step: u16, deg: i8, octave: i8, chord: ChordVoicing, vel: f32, gate: f32) -> NoteSpan {
    NoteSpan::at_step(
        step,
        PitchSpec::Degree {
            degree: deg,
            accidental: 0,
            octave,
            chord,
        },
    )
    .with_velocity(vel)
    .with_gate_steps(gate)
}

fn acid_span(step: u16, deg: i8, octave: i8, vel: f32, gate: f32, slide: bool) -> NoteSpan {
    let mut s = deg_span(step, deg, octave, ChordVoicing::Single, vel, gate);
    s.slide = slide;
    s
}

fn midi_span(step: u16, midi: u8, vel: f32, gate: f32) -> NoteSpan {
    NoteSpan::at_step(step, PitchSpec::Midi(midi))
        .with_velocity(vel)
        .with_gate_steps(gate)
}

fn pipe_main(g: &mut ProjectGraph, src: NodeId, dst: NodeId) -> Result<()> {
    g.connect_wire(
        (src, OutPort::Out),
        (dst, InPort::MainIn),
        WirePayload::signal_default(),
    )?;
    Ok(())
}

fn pipe_side(g: &mut ProjectGraph, src: NodeId, dst: NodeId) -> Result<()> {
    g.connect_wire(
        (src, OutPort::Out),
        (dst, InPort::SideIn),
        WirePayload::signal_default(),
    )?;
    Ok(())
}

pub fn build_all_patterns(g: &mut ProjectGraph, synths: &IronSynths) -> Result<IronPatterns> {
    // 1. 4-bar Circuit Harmony in A natural minor: Am (0) -> F (-2) -> G (-1) -> Em (-3)
    let harmony = g.insert_node(
        "Circuit Harmony",
        NodeBody::Curve(CurveSpec {
            length_steps: 64,
            clock: CurveClock::Section,
            domain: CurveDomain::Degrees,
            points: vec![
                CurvePoint {
                    step_pos: 0.0,
                    value: 0.0,
                    shape: SegmentShape::Hold,
                },
                CurvePoint {
                    step_pos: 16.0,
                    value: -2.0,
                    shape: SegmentShape::Hold,
                },
                CurvePoint {
                    step_pos: 32.0,
                    value: -1.0,
                    shape: SegmentShape::Hold,
                },
                CurvePoint {
                    step_pos: 48.0,
                    value: -3.0,
                    shape: SegmentShape::Hold,
                },
            ],
            ..CurveSpec::default()
        }),
    )?;

    // 2. 808 Kicks: Drexciya syncopated 2-bar break + Overload heavy break + Voltage Drop pulse
    let electro_kick = g.insert_node(
        "Electro Kick",
        NodeBody::Notes(NotesSpec {
            length_bars: 2,
            events: vec![
                midi_span(0, drum_midi::BD, 0.96, 1.5),
                midi_span(3, drum_midi::BD, 0.78, 1.0),
                midi_span(6, drum_midi::BD, 0.90, 1.4),
                midi_span(10, drum_midi::BD, 0.88, 1.2),
                midi_span(14, drum_midi::BD, 0.72, 0.9),
                midi_span(16, drum_midi::BD, 0.96, 1.5),
                midi_span(19, drum_midi::BD, 0.80, 1.0),
                midi_span(22, drum_midi::BD, 0.92, 1.4),
                midi_span(26, drum_midi::BD, 0.86, 1.2),
                midi_span(29, drum_midi::BD, 0.76, 0.9),
                midi_span(31, drum_midi::BD, 0.70, 0.8),
            ],
            ..NotesSpec::default()
        }),
    )?;
    synths.kick_808.wire_events(g, electro_kick)?;

    let overload_kick = g.insert_node(
        "Overload Kick",
        NodeBody::Notes(NotesSpec {
            length_bars: 2,
            events: vec![
                midi_span(0, drum_midi::BD, 0.98, 1.5),
                midi_span(3, drum_midi::BD, 0.84, 1.0),
                midi_span(6, drum_midi::BD, 0.94, 1.4),
                midi_span(8, drum_midi::BD, 0.86, 1.1),
                midi_span(10, drum_midi::BD, 0.92, 1.2),
                midi_span(14, drum_midi::BD, 0.80, 1.0),
                midi_span(16, drum_midi::BD, 0.98, 1.5),
                midi_span(19, drum_midi::BD, 0.84, 1.0),
                midi_span(22, drum_midi::BD, 0.94, 1.4),
                midi_span(26, drum_midi::BD, 0.90, 1.2),
                midi_span(28, drum_midi::BD, 0.84, 1.0),
                midi_span(30, drum_midi::BD, 0.88, 1.0),
            ],
            ..NotesSpec::default()
        }),
    )?;
    synths.kick_808.wire_events(g, overload_kick)?;

    let drop_pulse_kick = g.insert_node(
        "Sub Heartbeat",
        NodeBody::Notes(NotesSpec {
            length_bars: 4,
            events: vec![
                midi_span(0, drum_midi::BD, 0.82, 2.0),
                midi_span(32, drum_midi::BD, 0.78, 2.0),
            ],
            ..NotesSpec::default()
        }),
    )?;
    synths.kick_808.wire_events(g, drop_pulse_kick)?;

    // 3. TR-808 Electro Backbeat + Tuned Congas (with per-hit pitch/filter locks!) + Cowbell Euclid
    let mut cp_a = midi_span(4, drum_midi::CP, 0.86, 1.0);
    cp_a.locks.push((
        ParamTarget::node(synths.tr808.cp.filter, FILTER_CUTOFF),
        0.72,
    ));
    let mut cp_b = midi_span(12, drum_midi::CP, 0.92, 1.0);
    cp_b.locks.push((
        ParamTarget::node(synths.tr808.cp.filter, FILTER_CUTOFF),
        0.90,
    ));

    let groove_808 = g.insert_node(
        "808 Electro Groove",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                midi_span(0, drum_midi::CH, 0.68, 0.45),
                midi_span(2, drum_midi::CH, 0.76, 0.45),
                midi_span(4, drum_midi::SD, 0.90, 1.0),
                cp_a,
                midi_span(6, drum_midi::OH, 0.82, 1.40),
                midi_span(7, drum_midi::RS, 0.66, 0.40),
                midi_span(8, drum_midi::CH, 0.72, 0.45),
                midi_span(9, drum_midi::RS, 0.62, 0.40),
                midi_span(10, drum_midi::CH, 0.78, 0.45),
                midi_span(12, drum_midi::SD, 0.94, 1.0),
                cp_b,
                midi_span(14, drum_midi::OH, 0.86, 1.40),
                midi_span(15, drum_midi::CL, 0.68, 0.45),
            ],
            ..NotesSpec::default()
        }),
    )?;
    synths.tr808.wire_events(g, groove_808)?;

    let mut lc_hit = midi_span(2, drum_midi::LC, 0.80, 0.8);
    lc_hit.locks.push((
        ParamTarget::node(synths.tr808.lc.sampler, SAMPLER_COARSE),
        0.56,
    ));
    let mut hc_hit = midi_span(11, drum_midi::HC, 0.84, 0.8);
    hc_hit.locks.push((
        ParamTarget::node(synths.tr808.hc.sampler, SAMPLER_COARSE),
        0.62,
    ));

    let congas_raw = g.insert_node(
        "808 Conga Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                lc_hit,
                midi_span(5, drum_midi::MC, 0.76, 0.8),
                midi_span(7, drum_midi::HC, 0.72, 0.7),
                hc_hit,
                midi_span(14, drum_midi::LC, 0.78, 0.9),
                midi_span(15, drum_midi::MA, 0.62, 0.5),
            ],
            ..NotesSpec::default()
        }),
    )?;
    let tuned_congas = g.insert_node(
        "808 Swung Congas",
        NodeBody::Transform(TransformOp::Swing { amount: 0.16 }),
    )?;
    pipe_main(g, congas_raw, tuned_congas)?;
    synths.tr808.wire_events(g, tuned_congas)?;

    let cowbell_euclid = g.insert_node(
        "808 Cowbell Euclid",
        NodeBody::Euclidean(EuclidSpec {
            pulses: 5,
            steps: 16,
            rotate: 2,
            pitch: PitchSpec::Midi(drum_midi::CB_OR_CR),
            velocity: 0.76,
            accent: 0.16,
            gate: 0.55,
            ..EuclidSpec::default()
        }),
    )?;
    synths.tr808.wire_events(g, cowbell_euclid)?;

    // 4. TR-909 Hats/Snare + Euclidean(7, 16) Ride + 8-Bar Ratchet Snare Riser + Tom Turnaround
    let mut g9_evs = vec![midi_span(0, drum_midi::CB_OR_CR, 0.84, 4.0)];
    for bar in 0..8_u16 {
        let base = bar * 16;
        for s in [0_u16, 1, 4, 5, 8, 9, 12, 13] {
            g9_evs.push(midi_span(base + s, drum_midi::CH, 0.66, 0.42));
        }
        for s in [2_u16, 6, 10, 14] {
            g9_evs.push(midi_span(base + s, drum_midi::OH, 0.84, 1.45));
        }
        for s in [4_u16, 12] {
            g9_evs.push(midi_span(base + s, drum_midi::SD, 0.82, 0.95));
        }
    }
    let g9_raw = g.insert_node(
        "909 Groove Raw",
        NodeBody::Notes(NotesSpec {
            length_bars: 8,
            events: g9_evs,
            ..NotesSpec::default()
        }),
    )?;
    let groove_909 = g.insert_node(
        "909 Swung Groove",
        NodeBody::Transform(TransformOp::Swing { amount: 0.12 }),
    )?;
    pipe_main(g, g9_raw, groove_909)?;
    synths.tr909.wire_events(g, groove_909)?;

    let ride_euclid = g.insert_node(
        "909 Ride Euclid",
        NodeBody::Euclidean(EuclidSpec {
            pulses: 7,
            steps: 16,
            rotate: 1,
            pitch: PitchSpec::Midi(drum_midi::CY_OR_RD),
            velocity: 0.72,
            accent: 0.18,
            gate: 0.90,
            ..EuclidSpec::default()
        }),
    )?;
    synths.tr909.wire_events(g, ride_euclid)?;

    let mut roll_evs = Vec::new();
    for step in (64..112).step_by(4) {
        let p = (step - 64) as f32 / 64.0;
        let mut h = midi_span(step, drum_midi::SD, 0.42 + 0.35 * p, 0.8);
        h.locks.push((
            ParamTarget::node(synths.tr909.sd.filter, FILTER_CUTOFF),
            0.35 + 0.50 * p,
        ));
        roll_evs.push(h);
    }
    for step in (112..128).step_by(2) {
        let p = (step - 112) as f32 / 16.0;
        let mut h = midi_span(step, drum_midi::SD, 0.76 + 0.22 * p, 0.65);
        h.locks.push((
            ParamTarget::node(synths.tr909.sd.filter, FILTER_CUTOFF),
            0.85 + 0.14 * p,
        ));
        roll_evs.push(h);
    }
    let roll_raw = g.insert_node(
        "909 Roll Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 8,
            events: roll_evs,
            ..NotesSpec::default()
        }),
    )?;
    let snare_roll_909 = g.insert_node(
        "909 Ratchet Roll",
        NodeBody::Transform(TransformOp::Ratchet {
            count: 2,
            decay: -0.22,
        }),
    )?;
    pipe_main(g, roll_raw, snare_roll_909)?;
    synths.tr909.wire_events(g, snare_roll_909)?;

    let tom_cell = g.insert_node(
        "909 Tom Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 4,
            events: vec![
                midi_span(58, drum_midi::HT, 0.82, 0.8),
                midi_span(60, drum_midi::MT, 0.86, 0.8),
                midi_span(62, drum_midi::LT, 0.90, 0.9),
                midi_span(63, drum_midi::LT, 0.84, 0.7),
            ],
            ..NotesSpec::default()
        }),
    )?;
    let tom_turnaround = g.insert_node(
        "909 Tom Turnaround",
        NodeBody::Transform(TransformOp::Every {
            period: 2,
            cycle_hit: 2,
            op: Box::new(TransformOp::Ratchet {
                count: 2,
                decay: -0.25,
            }),
        }),
    )?;
    pipe_main(g, tom_cell, tom_turnaround)?;
    synths.tr909.wire_events(g, tom_turnaround)?;

    // 5. Acid 303 Lines: Tease (bars 5..8 entry), Main Riff (slides + vel=1.0 accents), Overload Riff
    let mut tease_evs = Vec::new();
    for bar in 4..8_u16 {
        let b = bar * 16;
        tease_evs.push(acid_span(b, 1, -2, 0.72, 0.8, false));
        tease_evs.push(acid_span(b + 3, 1, -2, 0.96, 1.1, true));
        tease_evs.push(acid_span(b + 4, 3, -2, 0.76, 0.7, false));
        tease_evs.push(acid_span(b + 7, 5, -2, 0.98, 1.1, true));
        tease_evs.push(acid_span(b + 8, 1, -1, 0.78, 0.7, false));
        tease_evs.push(acid_span(b + 11, 7, -2, 0.74, 0.7, false));
        tease_evs.push(acid_span(b + 14, 6, -2, 0.96, 1.1, true));
        tease_evs.push(acid_span(b + 15, 5, -2, 0.74, 0.7, false));
    }
    let acid_tease = g.insert_node(
        "Acid Tease",
        NodeBody::Notes(NotesSpec {
            length_bars: 8,
            events: tease_evs,
            ..NotesSpec::default()
        }),
    )?;
    synths.acid_303.wire_events(g, acid_tease)?;

    let acid_main_raw = g.insert_node(
        "Acid Main Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 2,
            events: vec![
                acid_span(0, 1, -2, 0.98, 0.85, false),
                acid_span(2, 1, -2, 0.72, 0.65, false),
                acid_span(3, 1, -1, 1.00, 1.15, true),
                acid_span(4, 3, -1, 0.78, 0.75, false),
                acid_span(6, 1, -2, 0.70, 0.65, false),
                acid_span(7, 7, -2, 0.98, 1.15, true),
                acid_span(8, 1, -1, 0.80, 0.75, false),
                acid_span(10, 5, -2, 0.74, 0.65, false),
                acid_span(11, 6, -2, 1.00, 1.15, true),
                acid_span(12, 5, -2, 0.78, 0.75, false),
                acid_span(14, 3, -2, 0.96, 1.10, true),
                acid_span(15, 2, -2, 0.74, 0.65, false),
                acid_span(16, 1, -2, 0.98, 0.85, false),
                acid_span(18, 5, -2, 0.74, 0.65, false),
                acid_span(19, 1, -1, 1.00, 1.15, true),
                acid_span(20, 2, -1, 0.80, 0.75, false),
                acid_span(22, 1, -2, 0.72, 0.65, false),
                acid_span(23, 5, -1, 1.00, 1.15, true),
                acid_span(24, 3, -1, 0.82, 0.75, false),
                acid_span(26, 1, -1, 0.74, 0.65, false),
                acid_span(27, 7, -2, 0.98, 1.15, true),
                acid_span(28, 6, -2, 0.78, 0.75, false),
                acid_span(30, 5, -2, 1.00, 1.15, true),
                acid_span(31, 3, -2, 0.76, 0.70, false),
            ],
            ..NotesSpec::default()
        }),
    )?;
    let acid_main = g.insert_node(
        "Acid Main Riff",
        NodeBody::Transform(TransformOp::Follow { voice_lead: false }),
    )?;
    pipe_main(g, acid_main_raw, acid_main)?;
    pipe_side(g, harmony, acid_main)?;
    synths.acid_303.wire_events(g, acid_main)?;

    let mut ov_scream = acid_span(11, 1, 0, 1.00, 1.20, true);
    ov_scream.locks.push((
        ParamTarget::node(synths.acid_303.filter, FILTER_CUTOFF),
        0.88,
    ));
    let mut ov_peak = acid_span(27, 3, 0, 1.00, 1.20, true);
    ov_peak.locks.push((
        ParamTarget::node(synths.acid_303.filter, FILTER_CUTOFF),
        0.94,
    ));

    let acid_ov_raw = g.insert_node(
        "Acid Overload Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 2,
            events: vec![
                acid_span(0, 1, -2, 1.00, 0.85, false),
                acid_span(1, 1, -2, 0.72, 0.60, false),
                acid_span(3, 1, -1, 1.00, 1.15, true),
                acid_span(4, 5, -1, 0.82, 0.75, false),
                acid_span(6, 3, -1, 0.98, 1.15, true),
                acid_span(7, 1, -1, 0.76, 0.65, false),
                acid_span(9, 7, -2, 0.98, 1.15, true),
                acid_span(10, 5, -2, 0.76, 0.65, false),
                ov_scream,
                acid_span(12, 7, -1, 0.84, 0.75, false),
                acid_span(14, 5, -1, 1.00, 1.15, true),
                acid_span(15, 3, -1, 0.78, 0.70, false),
                acid_span(16, 1, -2, 1.00, 0.85, false),
                acid_span(18, 1, -1, 0.98, 1.15, true),
                acid_span(19, 3, -1, 0.82, 0.75, false),
                acid_span(21, 5, -1, 1.00, 1.15, true),
                acid_span(22, 6, -1, 0.80, 0.75, false),
                acid_span(24, 5, -1, 0.98, 1.15, true),
                acid_span(25, 3, -1, 0.76, 0.65, false),
                ov_peak,
                acid_span(28, 2, 0, 0.84, 0.75, false),
                acid_span(30, 7, -1, 1.00, 1.15, true),
                acid_span(31, 5, -1, 0.80, 0.70, false),
            ],
            ..NotesSpec::default()
        }),
    )?;
    let acid_overload = g.insert_node(
        "Acid Overload",
        NodeBody::Transform(TransformOp::Follow { voice_lead: false }),
    )?;
    pipe_main(g, acid_ov_raw, acid_overload)?;
    pipe_side(g, harmony, acid_overload)?;
    synths.acid_303.wire_events(g, acid_overload)?;

    // 6. Fold Bass: Bar-5 Boot teaser + Main 16-step Electro Bass (`Follow` + `Fold(33..48)`)
    let mut ft_evs = Vec::new();
    for bar in 4..8_u16 {
        let b = bar * 16;
        ft_evs.push(deg_span(b, 1, -2, ChordVoicing::Single, 0.86, 2.5));
        ft_evs.push(deg_span(b + 6, 1, -2, ChordVoicing::Single, 0.82, 2.0));
        ft_evs.push(deg_span(b + 10, 5, -2, ChordVoicing::Single, 0.80, 2.0));
    }
    let fold_tease_raw = g.insert_node(
        "Fold Tease Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 8,
            events: ft_evs,
            ..NotesSpec::default()
        }),
    )?;
    let fold_tease = g.insert_node(
        "Fold Bass Tease",
        NodeBody::Transform(TransformOp::Follow { voice_lead: false }),
    )?;
    pipe_main(g, fold_tease_raw, fold_tease)?;
    pipe_side(g, harmony, fold_tease)?;
    synths.fold_bass.wire_events(g, fold_tease)?;

    let fold_raw = g.insert_node(
        "Fold Bass Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                deg_span(0, 1, -2, ChordVoicing::Single, 0.90, 1.6),
                deg_span(3, 1, -2, ChordVoicing::Single, 0.78, 0.9),
                deg_span(6, 1, -1, ChordVoicing::Single, 0.86, 1.4),
                deg_span(8, 1, -2, ChordVoicing::Single, 0.82, 1.2),
                deg_span(10, 5, -2, ChordVoicing::Single, 0.88, 1.4),
                deg_span(13, 7, -2, ChordVoicing::Single, 0.76, 0.9),
                deg_span(14, 1, -1, ChordVoicing::Single, 0.84, 1.2),
            ],
            ..NotesSpec::default()
        }),
    )?;
    let fold_harm = g.insert_node(
        "Fold Follow",
        NodeBody::Transform(TransformOp::Follow { voice_lead: false }),
    )?;
    pipe_main(g, fold_raw, fold_harm)?;
    pipe_side(g, harmony, fold_harm)?;
    let fold_groove = g.insert_node(
        "Fold Bass Groove",
        NodeBody::Transform(TransformOp::Fold {
            low_midi: 33,
            high_midi: 48,
        }),
    )?;
    pipe_main(g, fold_harm, fold_groove)?;
    synths.fold_bass.wire_events(g, fold_groove)?;

    // 7. Electro Stab (Detroit minor-7th chord hits following Circuit Harmony)
    let stab_raw = g.insert_node(
        "Detroit Stab Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 2,
            events: vec![
                deg_span(0, 1, -1, ChordVoicing::Seventh, 0.86, 2.2),
                deg_span(6, 1, -1, ChordVoicing::Seventh, 0.80, 1.8),
                deg_span(14, 3, -1, ChordVoicing::Triad, 0.74, 1.5),
                deg_span(22, 1, -1, ChordVoicing::Seventh, 0.84, 2.4),
                deg_span(28, 5, -1, ChordVoicing::Triad, 0.78, 2.0),
            ],
            ..NotesSpec::default()
        }),
    )?;
    let electro_stabs = g.insert_node(
        "Electro Stabs",
        NodeBody::Transform(TransformOp::Follow { voice_lead: true }),
    )?;
    pipe_main(g, stab_raw, electro_stabs)?;
    pipe_side(g, harmony, electro_stabs)?;
    synths.electro_stab.wire_events(g, electro_stabs)?;

    // 8. Gate Pad Chords + 16-step Rhythmic `Pad Gate Groove` Curve + 909 OH Sweep Curve
    let pad_raw = g.insert_node(
        "Gate Pad Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![deg_span(0, 1, -1, ChordVoicing::Ninth, 0.72, 15.5)],
            ..NotesSpec::default()
        }),
    )?;
    let gate_pad_chords = g.insert_node(
        "Gate Pad Chords",
        NodeBody::Transform(TransformOp::Follow { voice_lead: true }),
    )?;
    pipe_main(g, pad_raw, gate_pad_chords)?;
    pipe_side(g, harmony, gate_pad_chords)?;
    synths.gate_pad.wire_events(g, gate_pad_chords)?;

    // 16-step trance/electro rhythmic gate curve driving `Pad Gate` insert Filter cutoff
    let mut gate_pts = Vec::new();
    for step in [0_u16, 3, 6, 8, 11, 14] {
        gate_pts.push(CurvePoint {
            step_pos: f32::from(step),
            value: 0.92,
            shape: SegmentShape::Exp(-2.2),
        });
        gate_pts.push(CurvePoint {
            step_pos: (f32::from(step) + 1.85).min(15.9),
            value: 0.14,
            shape: SegmentShape::Hold,
        });
    }
    let pad_gate_curve = g.insert_node(
        "Pad Gate Groove",
        NodeBody::Curve(CurveSpec {
            length_steps: 16,
            clock: CurveClock::Section,
            domain: CurveDomain::Unipolar,
            points: gate_pts,
            ..CurveSpec::default()
        }),
    )?;

    let oh_sweep_curve = g.insert_node(
        "909 OH Sweep",
        NodeBody::Curve(CurveSpec {
            length_steps: 32,
            clock: CurveClock::Section,
            domain: CurveDomain::Unipolar,
            points: vec![
                CurvePoint {
                    step_pos: 0.0,
                    value: 0.55,
                    shape: SegmentShape::Smooth,
                },
                CurvePoint {
                    step_pos: 16.0,
                    value: 0.94,
                    shape: SegmentShape::Smooth,
                },
                CurvePoint {
                    step_pos: 31.0,
                    value: 0.58,
                    shape: SegmentShape::Linear,
                },
            ],
            ..CurveSpec::default()
        }),
    )?;

    Ok(IronPatterns {
        harmony,
        electro_kick,
        overload_kick,
        drop_pulse_kick,
        groove_808,
        tuned_congas,
        cowbell_euclid,
        groove_909,
        ride_euclid,
        snare_roll_909,
        tom_turnaround,
        acid_tease,
        acid_main,
        acid_overload,
        fold_tease,
        fold_groove,
        electro_stabs,
        gate_pad_chords,
        pad_gate_curve,
        oh_sweep_curve,
    })
}
