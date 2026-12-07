//! Harmonic progression, polymorphic `Events` cells, `Transform` pipelines, and per-hit
//! parameter `locks` for **"Afterglow"** (128 BPM · F natural minor).

use super::synths::{AfterglowSynths, FILTER_CUTOFF, SAMPLER_COARSE};
use anyhow::Result;
use cadence_core::graph::{
    ArpMode, ChordVoicing, CurveClock, CurveDomain, CurvePoint, CurveSpec, EuclidSpec, InPort,
    NodeBody, NodeId, NoteSpan, NotesSpec, OutPort, ParamTarget, PitchSpec, ProjectGraph,
    SegmentShape, TransformOp, TransposeMode, WirePayload,
};
use cadence_core::rack::drum_midi;

#[derive(Clone, Copy, Debug)]
pub struct AfterglowPatterns {
    pub harmony: NodeId,
    pub pad_chords: NodeId,
    pub drop_stabs: NodeId,
    pub sparkle_arp: NodeId,
    pub arp_node: NodeId,
    pub warm_sub: NodeId,
    pub rolling_bass: NodeId,
    pub anthem_hook: NodeId,
    pub hook_climax: NodeId,
    pub bell_counter: NodeId,
    pub four_kick: NodeId,
    pub build_kick: NodeId,
    pub tease_kit: NodeId,
    pub snare_build: NodeId,
    pub drop_backbeat: NodeId,
    pub drop_hats: NodeId,
    pub tom_fills: NodeId,
    pub climax_ride: NodeId,
    pub tech_euclid: NodeId,
    pub riser_phrase: NodeId,
    pub riser_sweep_curve: NodeId,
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

fn midi_span(step: u16, midi: u8, vel: f32, gate: f32) -> NoteSpan {
    NoteSpan::at_step(step, PitchSpec::Midi(midi))
        .with_velocity(vel)
        .with_gate_steps(gate)
}

fn trig_span(step: u16, vel: f32, gate: f32) -> NoteSpan {
    NoteSpan::at_step(step, PitchSpec::Trigger)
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

pub fn build_all_patterns(
    g: &mut ProjectGraph,
    synths: &AfterglowSynths,
) -> Result<AfterglowPatterns> {
    // 1. Shared 4-bar F-minor harmonic progression: Fm (0) -> Db (-2) -> Ab (+2) -> Eb (-1)
    let harmony = g.insert_node(
        "Afterglow Harmony",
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
                    value: 2.0,
                    shape: SegmentShape::Hold,
                },
                CurvePoint {
                    step_pos: 48.0,
                    value: -1.0,
                    shape: SegmentShape::Hold,
                },
            ],
            ..CurveSpec::default()
        }),
    )?;

    // Shared root 1-bar chord cell (unbound so Pad Chords, Drop Stabs & Sparkle Arp share it!)
    let chord_cell = g.insert_node(
        "Chord Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![deg_span(0, 1, 0, ChordVoicing::Seventh, 0.62, 15.5)],
            ..NotesSpec::default()
        }),
    )?;

    // Pad Chords: sustained lush 7th chords voice-led across Harmony
    let pad_chords = g.insert_node(
        "Pad Chords",
        NodeBody::Transform(TransformOp::Follow { voice_lead: true }),
    )?;
    pipe_main(g, chord_cell, pad_chords)?;
    pipe_side(g, harmony, pad_chords)?;
    synths.supersaw.wire_events(g, pad_chords)?;

    // Drop Stabs: syncopated modern EDM chord rhythm masking `Pad Chords`
    let stab_gate = g.insert_node(
        "Stab Rhythm",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                trig_span(0, 0.92, 2.5),
                trig_span(3, 0.86, 2.2),
                trig_span(6, 0.90, 2.5),
                trig_span(10, 0.84, 2.2),
                trig_span(12, 0.88, 2.0),
                trig_span(14, 0.82, 1.8),
            ],
            ..NotesSpec::default()
        }),
    )?;
    let stabs_follow = g.insert_node(
        "Stab Follow",
        NodeBody::Transform(TransformOp::Follow { voice_lead: true }),
    )?;
    pipe_main(g, chord_cell, stabs_follow)?;
    pipe_side(g, harmony, stabs_follow)?;
    let drop_stabs = g.insert_node("Drop Stabs", NodeBody::Transform(TransformOp::Mask))?;
    pipe_main(g, stabs_follow, drop_stabs)?;
    pipe_side(g, stab_gate, drop_stabs)?;
    synths.supersaw.wire_events(g, drop_stabs)?;

    // Sparkle Arp: UpDown arpeggiator over voice-led chords, transposed +12 st
    let arp_follow = g.insert_node(
        "Arp Harmony",
        NodeBody::Transform(TransformOp::Follow { voice_lead: false }),
    )?;
    pipe_main(g, chord_cell, arp_follow)?;
    pipe_side(g, harmony, arp_follow)?;
    let arp_node = g.insert_node(
        "Arp Engine",
        NodeBody::Transform(TransformOp::Arp {
            mode: ArpMode::UpDown,
            rate_div: 1,
            octaves: 2,
            gate: 0.72,
        }),
    )?;
    pipe_main(g, arp_follow, arp_node)?;
    let sparkle_arp = g.insert_node(
        "Sparkle Arp",
        NodeBody::Transform(TransformOp::Transpose {
            amount: 12,
            mode: TransposeMode::Semitones,
        }),
    )?;
    pipe_main(g, arp_node, sparkle_arp)?;
    synths.arp.wire_events(g, sparkle_arp)?;

    // Warm Sub & Rolling Bass: Folded into 36..48 (C2..C3) sub pocket
    let sub_cell = g.insert_node(
        "Sub Root",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![deg_span(0, 1, -1, ChordVoicing::Single, 0.54, 15.2)],
            ..NotesSpec::default()
        }),
    )?;
    let sub_follow = g.insert_node(
        "Sub Follow",
        NodeBody::Transform(TransformOp::Follow { voice_lead: false }),
    )?;
    pipe_main(g, sub_cell, sub_follow)?;
    pipe_side(g, harmony, sub_follow)?;
    let warm_sub = g.insert_node(
        "Warm Sub",
        NodeBody::Transform(TransformOp::Fold {
            low_midi: 38,
            high_midi: 50,
        }),
    )?;
    pipe_main(g, sub_follow, warm_sub)?;
    synths.bass.wire_events(g, warm_sub)?;

    let roll_cell = g.insert_node(
        "Rolling Pulse",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                deg_span(2, 1, -1, ChordVoicing::Single, 0.92, 1.4),
                deg_span(3, 1, -1, ChordVoicing::Single, 0.78, 0.9),
                deg_span(6, 1, -1, ChordVoicing::Single, 0.90, 1.4),
                deg_span(7, 5, -1, ChordVoicing::Single, 0.80, 0.9),
                deg_span(10, 1, -1, ChordVoicing::Single, 0.92, 1.4),
                deg_span(11, 1, -1, ChordVoicing::Single, 0.76, 0.9),
                deg_span(14, 8, -1, ChordVoicing::Single, 0.88, 1.2),
                deg_span(15, 5, -1, ChordVoicing::Single, 0.82, 0.9),
            ],
            ..NotesSpec::default()
        }),
    )?;
    let roll_follow = g.insert_node(
        "Rolling Follow",
        NodeBody::Transform(TransformOp::Follow { voice_lead: false }),
    )?;
    pipe_main(g, roll_cell, roll_follow)?;
    pipe_side(g, harmony, roll_follow)?;
    let rolling_bass = g.insert_node(
        "Rolling Bass",
        NodeBody::Transform(TransformOp::Fold {
            low_midi: 38,
            high_midi: 50,
        }),
    )?;
    pipe_main(g, roll_follow, rolling_bass)?;
    synths.bass.wire_events(g, rolling_bass)?;

    // Anthem Hook & Climax Octave Stack
    let hook_notes = g.insert_node(
        "Hook Melody",
        NodeBody::Notes(NotesSpec {
            length_bars: 2,
            events: vec![
                deg_span(0, 5, 1, ChordVoicing::Single, 0.90, 2.6),
                deg_span(3, 6, 1, ChordVoicing::Single, 0.84, 2.2),
                deg_span(6, 5, 1, ChordVoicing::Single, 0.88, 1.8),
                deg_span(8, 3, 1, ChordVoicing::Single, 0.92, 3.5),
                deg_span(14, 4, 1, ChordVoicing::Single, 0.80, 1.6),
                deg_span(16, 5, 1, ChordVoicing::Single, 0.92, 2.6),
                deg_span(19, 8, 1, ChordVoicing::Single, 0.95, 2.4),
                deg_span(22, 7, 1, ChordVoicing::Single, 0.86, 1.8),
                deg_span(24, 5, 1, ChordVoicing::Single, 0.90, 5.5),
            ],
            ..NotesSpec::default()
        }),
    )?;
    let anthem_hook = g.insert_node(
        "Anthem Hook",
        NodeBody::Transform(TransformOp::Velocity { scale: 0.92 }),
    )?;
    pipe_main(g, hook_notes, anthem_hook)?;
    synths.lead.wire_events(g, anthem_hook)?;

    let hook_oct = g.insert_node(
        "Hook High Octave",
        NodeBody::Transform(TransformOp::Transpose {
            amount: 12,
            mode: TransposeMode::Semitones,
        }),
    )?;
    pipe_main(g, hook_notes, hook_oct)?;
    let hook_oct_soft = g.insert_node(
        "Hook Halo Vel",
        NodeBody::Transform(TransformOp::Velocity { scale: 0.68 }),
    )?;
    pipe_main(g, hook_oct, hook_oct_soft)?;
    let hook_climax = g.insert_node("Hook Climax", NodeBody::Transform(TransformOp::Stack))?;
    pipe_main(g, hook_notes, hook_climax)?;
    pipe_side(g, hook_oct_soft, hook_climax)?;
    synths.lead.wire_events(g, hook_climax)?;

    // Shimmer Bell counter-melody with micro-timing & ratchets
    let mut b1 = deg_span(4, 8, 1, ChordVoicing::Single, 0.78, 2.0);
    b1.start_tick += 29;
    let mut b2 = deg_span(10, 5, 1, ChordVoicing::Single, 0.74, 2.0);
    b2.ratchet = 2;
    let b3 = deg_span(20, 9, 1, ChordVoicing::Single, 0.82, 3.0);
    let mut b4 = deg_span(28, 7, 1, ChordVoicing::Single, 0.76, 2.5);
    b4.start_tick -= 24;
    let bell_counter = g.insert_node(
        "Bell Shimmer",
        NodeBody::Notes(NotesSpec {
            length_bars: 2,
            events: vec![b1, b2, b3, b4],
            ..NotesSpec::default()
        }),
    )?;
    synths.bell.wire_events(g, bell_counter)?;

    // Analog Kick patterns (also feed SidechainTrig in score_mix.rs!)
    let four_kick = g.insert_node(
        "Four Kick",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                trig_span(0, 0.96, 1.0),
                trig_span(4, 0.94, 1.0),
                trig_span(8, 0.96, 1.0),
                trig_span(12, 0.94, 1.0),
            ],
            ..NotesSpec::default()
        }),
    )?;
    synths.kick.wire_events(g, four_kick)?;

    // Build Kick: accelerating 8ths across first 7 bars of Build, silent on bar 8 breath!
    let mut bk_events = Vec::new();
    for step in (0..112).step_by(2) {
        bk_events.push(trig_span(step, 0.84, 0.8));
    }
    let build_kick = g.insert_node(
        "Build Kick",
        NodeBody::Notes(NotesSpec {
            length_bars: 8,
            events: bk_events,
            ..NotesSpec::default()
        }),
    )?;
    synths.kick.wire_events(g, build_kick)?;

    // Tease Kit: light swung closed hats + rim + soft clap
    let tease_raw = g.insert_node(
        "Tease Perc Raw",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                midi_span(2, drum_midi::CH, 0.68, 0.5),
                midi_span(4, drum_midi::CP, 0.72, 0.8),
                midi_span(6, drum_midi::CH, 0.66, 0.5),
                midi_span(9, drum_midi::RS, 0.64, 0.5),
                midi_span(10, drum_midi::CH, 0.70, 0.5),
                midi_span(12, drum_midi::CP, 0.74, 0.8),
                midi_span(14, drum_midi::OH, 0.68, 1.0),
            ],
            ..NotesSpec::default()
        }),
    )?;
    let tease_kit = g.insert_node(
        "Tease Kit",
        NodeBody::Transform(TransformOp::Swing { amount: 0.14 }),
    )?;
    pipe_main(g, tease_raw, tease_kit)?;
    synths.edm_kit.wire_events(g, tease_kit)?;

    // Snare Build: 8-bar festival snare roll (quarters -> 8ths -> 16ths -> ratcheted 32nds)
    // with per-hit `NoteSpan.locks` sweeping SD pitch (0 -> +12 st) and SD filter cutoff!
    let mut sb_events = Vec::new();
    let sd_pitch_t = ParamTarget::node(synths.edm_kit.sd.sampler, SAMPLER_COARSE);
    let sd_flt_t = ParamTarget::node(synths.edm_kit.sd.filter, FILTER_CUTOFF);
    for bar in 0..8_u16 {
        let stride: u16 = match bar {
            0..=1 => 4,
            2..=3 => 2,
            4..=6 => 1,
            _ => 1,
        };
        for s in (0..16).step_by(usize::from(stride)) {
            let step = bar * 16 + s;
            if step >= 120 {
                // Pre-drop 2-beat breath with stereo HT -> LT tom turnaround at steps 124, 126!
                continue;
            }
            let prog = f32::from(step) / 120.0;
            let mut hit = midi_span(step, drum_midi::SD, 0.55 + 0.42 * prog, 0.6);
            if step >= 96 {
                hit.ratchet = 2;
            }
            // Coarse tune norm: 0.5 = 0 st, 0.625 = +12 st
            hit.locks.push((sd_pitch_t, 0.50 + 0.125 * prog));
            hit.locks.push((sd_flt_t, 0.62 + 0.36 * prog));
            sb_events.push(hit);
        }
    }
    sb_events.push(midi_span(124, drum_midi::HT, 0.92, 0.9));
    sb_events.push(midi_span(126, drum_midi::LT, 0.96, 1.2));
    let snare_build = g.insert_node(
        "Festival Snare Build",
        NodeBody::Notes(NotesSpec {
            length_bars: 8,
            events: sb_events,
            ..NotesSpec::default()
        }),
    )?;
    synths.edm_kit.wire_events(g, snare_build)?;

    // Drop Backbeat: bar-1 crash + layered SD & CP on 2 and 4
    let mut db_events = vec![midi_span(0, drum_midi::CB_OR_CR, 0.90, 4.0)];
    for bar in 0..8_u16 {
        for beat_step in [4_u16, 12_u16] {
            let st = bar * 16 + beat_step;
            db_events.push(midi_span(st, drum_midi::SD, 0.94, 1.0));
            db_events.push(midi_span(st, drum_midi::CP, 0.88, 1.0));
        }
    }
    let drop_backbeat = g.insert_node(
        "Drop Backbeat",
        NodeBody::Notes(NotesSpec {
            length_bars: 8,
            events: db_events,
            ..NotesSpec::default()
        }),
    )?;
    synths.edm_kit.wire_events(g, drop_backbeat)?;

    // Drop Hats: swung 16th CH + offbeat OH (choke group 1 cuts OH cleanly on next CH!)
    let hats_raw = g.insert_node(
        "Drop Hats Raw",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                midi_span(0, drum_midi::CH, 0.72, 0.45),
                midi_span(1, drum_midi::CH, 0.54, 0.40),
                midi_span(2, drum_midi::OH, 0.88, 1.50),
                midi_span(4, drum_midi::CH, 0.74, 0.45),
                midi_span(6, drum_midi::OH, 0.86, 1.50),
                midi_span(7, drum_midi::CH, 0.58, 0.40),
                midi_span(8, drum_midi::CH, 0.72, 0.45),
                midi_span(10, drum_midi::OH, 0.90, 1.50),
                midi_span(12, drum_midi::CH, 0.74, 0.45),
                midi_span(13, drum_midi::CH, 0.56, 0.40),
                midi_span(14, drum_midi::OH, 0.88, 1.50),
                midi_span(15, drum_midi::CH, 0.62, 0.40),
            ],
            ..NotesSpec::default()
        }),
    )?;
    let hats_swung = g.insert_node(
        "Hats Swing",
        NodeBody::Transform(TransformOp::Swing { amount: 0.14 }),
    )?;
    pipe_main(g, hats_raw, hats_swung)?;
    let drop_hats = g.insert_node(
        "Drop Hats",
        NodeBody::Transform(TransformOp::Degrade {
            prob: 0.94,
            seed: 78,
        }),
    )?;
    pipe_main(g, hats_swung, drop_hats)?;
    synths.edm_kit.wire_events(g, drop_hats)?;

    // Every-4-bars Tom Turnaround Fill
    let tom_bar = g.insert_node(
        "Tom Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 4,
            events: vec![
                midi_span(58, drum_midi::HT, 0.84, 0.8),
                midi_span(60, drum_midi::HT, 0.88, 0.8),
                midi_span(62, drum_midi::LT, 0.92, 1.0),
                midi_span(63, drum_midi::LT, 0.86, 0.8),
            ],
            ..NotesSpec::default()
        }),
    )?;
    let tom_fills = g.insert_node(
        "Tom Turnaround",
        NodeBody::Transform(TransformOp::Every {
            period: 2,
            cycle_hit: 2,
            op: Box::new(TransformOp::Ratchet {
                count: 2,
                decay: -0.25,
            }),
        }),
    )?;
    pipe_main(g, tom_bar, tom_fills)?;
    synths.edm_kit.wire_events(g, tom_fills)?;

    // Climax Ride + Euclidean(5, 16) Rimshot
    let mut rd_evs = Vec::new();
    for s in (0..16).step_by(2) {
        rd_evs.push(midi_span(s, drum_midi::CY_OR_RD, 0.74, 1.2));
    }
    let climax_ride = g.insert_node(
        "Climax Ride",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: rd_evs,
            ..NotesSpec::default()
        }),
    )?;
    synths.edm_kit.wire_events(g, climax_ride)?;

    let tech_euclid = g.insert_node(
        "Tech Rim Euclid",
        NodeBody::Euclidean(EuclidSpec {
            pulses: 5,
            steps: 16,
            rotate: 1,
            pitch: PitchSpec::Midi(drum_midi::RS),
            velocity: 0.76,
            accent: 0.16,
            gate: 0.5,
            ..EuclidSpec::default()
        }),
    )?;
    synths.edm_kit.wire_events(g, tech_euclid)?;

    // FX Riser 8-bar sweep + bandpass automation curve
    let mut riser_a = deg_span(0, 1, 1, ChordVoicing::Fifth, 0.85, 64.0);
    riser_a.slide = true;
    let mut riser_b = deg_span(64, 1, 1, ChordVoicing::Fifth, 0.85, 54.0);
    riser_b.slide = true;
    let riser_phrase = g.insert_node(
        "Build Riser",
        NodeBody::Notes(NotesSpec {
            length_bars: 8,
            events: vec![riser_a, riser_b],
            ..NotesSpec::default()
        }),
    )?;
    synths.riser.wire_events(g, riser_phrase)?;

    let riser_sweep_curve = g.insert_node(
        "Riser Cutoff Arc",
        NodeBody::Curve(CurveSpec {
            length_steps: 128,
            clock: CurveClock::Section,
            domain: CurveDomain::Unipolar,
            points: vec![
                CurvePoint {
                    step_pos: 0.0,
                    value: 0.08,
                    shape: SegmentShape::Exp(2.4),
                },
                CurvePoint {
                    step_pos: 120.0,
                    value: 0.92,
                    shape: SegmentShape::Linear,
                },
                CurvePoint {
                    step_pos: 127.0,
                    value: 0.12,
                    shape: SegmentShape::Hold,
                },
            ],
            ..CurveSpec::default()
        }),
    )?;

    Ok(AfterglowPatterns {
        harmony,
        pad_chords,
        drop_stabs,
        sparkle_arp,
        arp_node,
        warm_sub,
        rolling_bass,
        anthem_hook,
        hook_climax,
        bell_counter,
        four_kick,
        build_kick,
        tease_kit,
        snare_build,
        drop_backbeat,
        drop_hats,
        tom_fills,
        climax_ride,
        tech_euclid,
        riser_phrase,
        riser_sweep_curve,
    })
}
