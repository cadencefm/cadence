//! Harmonic progression, polymorphic `Events` cells, `Transform` pipelines, per-hit
//! parameter locks, and 64-bar `CurveClock::Song` automation arcs for **"Afterglow"**
//! (128 BPM · F natural minor).

use super::synths::{AfterglowSynths, FILTER_CUTOFF, SAMPLER_COARSE};
use anyhow::Result;
use cadence_core::dsp::log_to_norm;
use cadence_core::graph::{
    ArpMode, ChordVoicing, CurveClock, CurveDomain, CurvePoint, CurveSeed, CurveSpec, EuclidSpec,
    InPort, NodeBody, NodeId, NoteSpan, NotesSpec, OutPort, ParamTarget, PitchSpec, ProjectGraph,
    SegmentShape, TransformOp, TransposeMode, WirePayload, TICKS_PER_STEP,
};
use cadence_core::music::steps_to_ticks;
use cadence_core::rack::drum_midi;

#[derive(Clone, Copy, Debug)]
pub struct AfterglowPatterns {
    pub gate_pulse: NodeId,
    pub lush_pad: NodeId,
    pub drop_stabs: NodeId,
    pub arp_shimmer: NodeId,
    pub arp_32nd_lift: NodeId,
    pub hook_tease: NodeId,
    pub hook_drop: NodeId,
    pub hook_climax: NodeId,
    pub bell_shimmer: NodeId,
    pub warm_sub: NodeId,
    pub rolling_bass: NodeId,
    pub rolling_bass_tease: NodeId,
    pub kick_4x4: NodeId,
    pub kick_build: NodeId,
    pub live_hats_soft: NodeId,
    pub live_hats_med: NodeId,
    pub live_hats_drop: NodeId,
    pub live_hats_full: NodeId,
    pub open_hat_soft: NodeId,
    pub open_hat_med: NodeId,
    pub open_hat_drop: NodeId,
    pub open_hat_full: NodeId,
    pub rim_soft: NodeId,
    pub rim_med: NodeId,
    pub rim_drop: NodeId,
    pub rim_full: NodeId,
    pub rim_pan_motion: NodeId,
    pub backbeat_clap: NodeId,
    pub drop_backbeat_98: NodeId,
    pub drop_backbeat_full: NodeId,
    pub drop_crash_med: NodeId,
    pub drop_crash_98: NodeId,
    pub drop_crash_full: NodeId,
    pub release_crash: NodeId,
    pub climax_ride: NodeId,
    pub snare_build: NodeId,
    pub euclid_perc: NodeId,
    pub fx_riser: NodeId,
    pub fx_impact: NodeId,
    pub filter_lift_arc: NodeId,
    pub drop_wash_arc: NodeId,
    pub gate_pump_arc: NodeId,
    pub sweep_cutoff_arc: NodeId,
    pub sweep_pitch_arc: NodeId,
    pub sweep_gain_arc: NodeId,
}

fn deg_span(step: u16, degree: i8, vel: f32, gate: f32) -> NoteSpan {
    NoteSpan::at_step(
        step,
        PitchSpec::Degree {
            degree,
            accidental: 0,
            octave: 0,
            chord: ChordVoicing::Single,
        },
    )
    .with_velocity(vel)
    .with_gate_steps(gate)
}

fn deg_span_offset(step: u16, offset_steps: f32, degree: i8, vel: f32, gate: f32) -> NoteSpan {
    let start_tick =
        u32::from(step) * TICKS_PER_STEP + (offset_steps * (TICKS_PER_STEP as f32)).round() as u32;
    NoteSpan::new(
        start_tick,
        steps_to_ticks(f64::from(gate)),
        PitchSpec::Degree {
            degree,
            accidental: 0,
            octave: 0,
            chord: ChordVoicing::Single,
        },
    )
    .with_velocity(vel)
}

fn degree_chord_span(step: u16, degrees: &[i8], vel: f32, gate: f32) -> NoteSpan {
    NoteSpan::chord(
        u32::from(step) * TICKS_PER_STEP,
        steps_to_ticks(f64::from(gate)),
        degrees.iter().map(|&d| PitchSpec::degree(d)).collect(),
    )
    .with_velocity(vel)
}

fn midi_span(step: u16, midi: u8, vel: f32, gate: f32) -> NoteSpan {
    NoteSpan::at_step(step, PitchSpec::Midi(midi))
        .with_velocity(vel)
        .with_gate_steps(gate)
}

fn midi_chord_span(step: u16, midis: &[u8], vel: f32, gate: f32) -> NoteSpan {
    NoteSpan::chord(
        u32::from(step) * TICKS_PER_STEP,
        steps_to_ticks(f64::from(gate)),
        midis.iter().map(|&m| PitchSpec::Midi(m)).collect(),
    )
    .with_velocity(vel)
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

fn lin_points(pairs: &[(u16, f32)]) -> Vec<CurvePoint> {
    pairs
        .iter()
        .map(|&(step, value)| CurvePoint {
            step_pos: f32::from(step),
            value,
            shape: SegmentShape::Linear,
        })
        .collect()
}

fn hold_points(pairs: &[(u16, f32)]) -> Vec<CurvePoint> {
    pairs
        .iter()
        .map(|&(step, value)| CurvePoint {
            step_pos: f32::from(step),
            value,
            shape: SegmentShape::Hold,
        })
        .collect()
}

fn vel_branch(g: &mut ProjectGraph, name: &str, src: NodeId, scale: f32) -> Result<NodeId> {
    let n = g.insert_node(name, NodeBody::Transform(TransformOp::Velocity { scale }))?;
    pipe_main(g, src, n)?;
    Ok(n)
}

#[inline]
fn coarse_norm(semitones: f32) -> f32 {
    ((semitones + 48.0) / 96.0).clamp(0.0, 1.0)
}

#[inline]
fn cutoff_norm(hz: f32) -> f32 {
    log_to_norm(hz, 20.0, 20_000.0)
}

pub fn build_all_patterns(
    g: &mut ProjectGraph,
    synths: &AfterglowSynths,
) -> Result<AfterglowPatterns> {
    // 1. Rhythmic gate pattern driving `Music Filter`'s step envelope (active on Build #2)
    let gate_pulse = g.insert_node(
        "Gate Pulse",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: [0_u16, 2, 5, 8, 11, 14]
                .into_iter()
                .map(|s| trig_span(s, 1.0, 0.5))
                .collect(),
            ..NotesSpec::default()
        }),
    )?;

    // 2. Shared 4-bar F-minor harmonic progression: Fm (0) -> Db (-2) -> Ab (+2) -> Eb (-1)
    let harmony = g.insert_node(
        "Harmony",
        NodeBody::Curve(CurveSpec {
            length_steps: 64,
            clock: CurveClock::Song,
            domain: CurveDomain::Degrees,
            points: hold_points(&[(0, 0.0), (16, -2.0), (32, 2.0), (48, -1.0)]),
            ..CurveSpec::default()
        }),
    )?;

    // 3. Shared 1-bar sustained chord cell `[1, 3, 5, 8]` -> `Pad Chords` -> `Lush Pad`
    let chord_cell = g.insert_node(
        "Chord Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![degree_chord_span(0, &[1, 3, 5, 8], 0.70, 14.8)],
            ..NotesSpec::default()
        }),
    )?;
    let pad_chords = g.insert_node(
        "Pad Chords",
        NodeBody::Transform(TransformOp::Follow { voice_lead: false }),
    )?;
    pipe_main(g, chord_cell, pad_chords)?;
    pipe_side(g, harmony, pad_chords)?;
    let lush_pad = vel_branch(g, "Lush Pad", pad_chords, 0.54)?;
    synths.supersaw.wire_events(g, lush_pad)?;

    // 4. Pumping EDM Drop supersaw stabs: `x..x..x...x.x...` (`0, 3, 6, 10, 12`)
    let stab_cell = g.insert_node(
        "Stab Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: (0..16_u16)
                .map(|s| degree_chord_span(s, &[1, 3, 5, 8], 0.94, 2.9))
                .collect(),
            ..NotesSpec::default()
        }),
    )?;
    let stab_followed = g.insert_node(
        "Stab Follow",
        NodeBody::Transform(TransformOp::Follow { voice_lead: false }),
    )?;
    pipe_main(g, stab_cell, stab_followed)?;
    pipe_side(g, harmony, stab_followed)?;
    let stab_rhythm = g.insert_node(
        "Stab Rhythm",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: [0_u16, 3, 6, 10, 12]
                .into_iter()
                .map(|s| trig_span(s, 1.0, 0.5))
                .collect(),
            ..NotesSpec::default()
        }),
    )?;
    let drop_stabs = g.insert_node("Drop Stabs", NodeBody::Transform(TransformOp::Mask))?;
    pipe_main(g, stab_followed, drop_stabs)?;
    pipe_side(g, stab_rhythm, drop_stabs)?;
    synths.supersaw.wire_events(g, drop_stabs)?;

    // 5. Sparkling Arp (`Arp Shimmer` 16ths + `Arp 32nd Lift` 32nds on Build #2 & Climax)
    let sparkle_arp = g.insert_node(
        "Sparkle Arp",
        NodeBody::Transform(TransformOp::Arp {
            mode: ArpMode::UpDown,
            rate_div: 1,
            octaves: 1,
            gate: 0.72,
        }),
    )?;
    pipe_main(g, pad_chords, sparkle_arp)?;
    let arp_accent = g.insert_node(
        "Arp Accent",
        NodeBody::Curve(CurveSpec {
            length_steps: 8,
            clock: CurveClock::Section,
            domain: CurveDomain::Unipolar,
            points: lin_points(&[(0, 0.96), (3, 0.56), (5, 0.88), (7, 0.62)]),
            ..CurveSpec::default()
        }),
    )?;
    let arp_shaped = g.insert_node("Arp Shaped", NodeBody::Transform(TransformOp::Shape))?;
    pipe_main(g, sparkle_arp, arp_shaped)?;
    pipe_side(g, arp_accent, arp_shaped)?;
    let arp_vel = vel_branch(g, "Arp Vel", arp_shaped, 0.80)?;
    let arp_shimmer = g.insert_node(
        "Arp Shimmer",
        NodeBody::Transform(TransformOp::Transpose {
            amount: 12,
            mode: TransposeMode::Semitones,
        }),
    )?;
    pipe_main(g, arp_vel, arp_shimmer)?;
    synths.arp.wire_events(g, arp_shimmer)?;

    let arp_32nd = g.insert_node(
        "Arp 32nd",
        NodeBody::Transform(TransformOp::Arp {
            mode: ArpMode::UpDown,
            rate_div: 2,
            octaves: 1,
            gate: 0.36,
        }),
    )?;
    pipe_main(g, pad_chords, arp_32nd)?;
    let arp_32nd_vel = vel_branch(g, "Arp 32nd Vel", arp_32nd, 0.86)?;
    let arp_32nd_lift = g.insert_node(
        "Arp 32nd Lift",
        NodeBody::Transform(TransformOp::Transpose {
            amount: 12,
            mode: TransposeMode::Semitones,
        }),
    )?;
    pipe_main(g, arp_32nd_vel, arp_32nd_lift)?;
    synths.arp.wire_events(g, arp_32nd_lift)?;

    // 6. 4-bar vocal-anthem lead hook (Fm -> Db -> Ab -> Eb)
    let hook_main = g.insert_node(
        "Afterglow Hook",
        NodeBody::Notes(NotesSpec {
            length_bars: 4,
            events: vec![
                // Bar 1 (Fm)
                deg_span(0, 12, 0.92, 2.6),
                deg_span(3, 14, 0.88, 2.5),
                deg_span(6, 15, 0.96, 3.2),
                deg_span(10, 14, 0.82, 1.7),
                deg_span(12, 12, 0.86, 1.8),
                deg_span(14, 11, 0.80, 1.6),
                // Bar 2 (Dbmaj7)
                deg_span(16, 10, 0.90, 2.6),
                deg_span(19, 12, 0.88, 2.5),
                deg_span(22, 13, 0.92, 3.2),
                deg_span(26, 12, 0.84, 1.7),
                deg_span(28, 10, 0.82, 3.0),
                // Bar 3 (Abmaj7 — euphoric high G5 peak)
                deg_span(32, 12, 0.92, 2.6),
                deg_span(35, 14, 0.90, 2.5),
                deg_span(38, 16, 1.00, 3.5),
                deg_span(42, 15, 0.88, 1.7),
                deg_span(44, 14, 0.86, 1.8),
                deg_span(46, 12, 0.84, 1.6),
                // Bar 4 (Ebadd9 — lift back to C5)
                deg_span(48, 11, 0.90, 2.6),
                deg_span(51, 14, 0.92, 2.5),
                deg_span(54, 15, 0.96, 2.8),
                deg_span(58, 14, 0.86, 1.7),
                deg_span(60, 11, 0.82, 1.8),
                deg_span(62, 9, 0.78, 1.6),
            ],
            ..NotesSpec::default()
        }),
    )?;

    let tease_mask = g.insert_node(
        "Tease Mask",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: (0..8_u16).map(|s| trig_span(s, 1.0, 0.5)).collect(),
            ..NotesSpec::default()
        }),
    )?;
    let hook_tease_raw =
        g.insert_node("Hook Tease Mask", NodeBody::Transform(TransformOp::Mask))?;
    pipe_main(g, hook_main, hook_tease_raw)?;
    pipe_side(g, tease_mask, hook_tease_raw)?;
    let hook_tease = vel_branch(g, "Hook Tease", hook_tease_raw, 0.60)?;
    synths.lead.wire_events(g, hook_tease)?;

    let hook_drop = vel_branch(g, "Hook Drop", hook_main, 0.92)?;
    synths.lead.wire_events(g, hook_drop)?;

    let hook_high = g.insert_node(
        "Hook High",
        NodeBody::Transform(TransformOp::Transpose {
            amount: 12,
            mode: TransposeMode::Semitones,
        }),
    )?;
    pipe_main(g, hook_main, hook_high)?;
    let hook_halo = vel_branch(g, "Hook Halo", hook_high, 0.42)?;
    let hook_stack = g.insert_node("Hook Stack", NodeBody::Transform(TransformOp::Stack))?;
    pipe_main(g, hook_main, hook_stack)?;
    pipe_side(g, hook_halo, hook_stack)?;
    let hook_climax = g.insert_node(
        "Hook Climax",
        NodeBody::Transform(TransformOp::Every {
            period: 2,
            cycle_hit: 2,
            op: Box::new(TransformOp::Velocity { scale: 1.0 }),
        }),
    )?;
    pipe_main(g, hook_main, hook_climax)?;
    pipe_side(g, hook_stack, hook_climax)?;
    synths.lead.wire_events(g, hook_climax)?;

    // 7. Shimmering bell counter-melody with sub-step flourishes & step-12 ratchet
    let mut bell_step12 = deg_span(12, 14, 0.80, 1.0);
    bell_step12.ratchet = 2;
    let bell_raw = g.insert_node(
        "Bell Shimmer Raw",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                deg_span(1, 12, 0.80, 0.85),
                deg_span(3, 14, 0.80, 0.425),
                deg_span_offset(3, 0.5, 15, 0.80, 0.425),
                deg_span(6, 16, 0.80, 0.425),
                deg_span_offset(6, 0.5, 15, 0.80, 0.425),
                deg_span(7, 14, 0.80, 0.85),
                deg_span(9, 12, 0.80, 0.85),
                deg_span(11, 11, 0.80, 0.425),
                deg_span_offset(11, 0.5, 12, 0.80, 0.425),
                bell_step12,
                deg_span(14, 15, 0.80, 0.425),
                deg_span_offset(14, 0.5, 16, 0.80, 0.425),
            ],
            ..NotesSpec::default()
        }),
    )?;
    let bell_shimmer = vel_branch(g, "Bell Shimmer", bell_raw, 0.92)?;
    synths.bell.wire_events(g, bell_shimmer)?;

    // 8. Rolling Club Bass & Warm Sub derived from `Harmony` -> `Fold(36..48)`
    let bass_cell = g.insert_node(
        "Bass Rhythm",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: [2_u16, 3, 6, 7, 10, 11, 13, 14, 15]
                .into_iter()
                .map(|s| deg_span(s, 1, 0.90, 0.80))
                .collect(),
            ..NotesSpec::default()
        }),
    )?;
    let bass_follow = g.insert_node(
        "Bass Follow",
        NodeBody::Transform(TransformOp::Follow { voice_lead: false }),
    )?;
    pipe_main(g, bass_cell, bass_follow)?;
    pipe_side(g, harmony, bass_follow)?;
    let bass_folded = g.insert_node(
        "Bass Fold",
        NodeBody::Transform(TransformOp::Fold {
            low_midi: 36,
            high_midi: 48,
        }),
    )?;
    pipe_main(g, bass_follow, bass_folded)?;
    let bass_bounce = g.insert_node(
        "Bass Bounce",
        NodeBody::Curve(CurveSpec {
            length_steps: 4,
            clock: CurveClock::Section,
            domain: CurveDomain::Unipolar,
            points: hold_points(&[(0, 0.72), (2, 0.98), (3, 0.78)]),
            ..CurveSpec::default()
        }),
    )?;
    let rolling_bass_core =
        g.insert_node("Rolling Bass Core", NodeBody::Transform(TransformOp::Shape))?;
    pipe_main(g, bass_folded, rolling_bass_core)?;
    pipe_side(g, bass_bounce, rolling_bass_core)?;
    let rolling_bass = vel_branch(g, "Rolling Bass", rolling_bass_core, 1.0)?;
    let rolling_bass_tease = vel_branch(g, "Rolling Bass Tease", rolling_bass_core, 0.72)?;
    synths.bass.wire_events(g, rolling_bass)?;
    synths.bass.wire_events(g, rolling_bass_tease)?;

    let sub_cell = g.insert_node(
        "Sub Cell",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![deg_span(0, 1, 0.56, 11.0)],
            ..NotesSpec::default()
        }),
    )?;
    let sub_follow = g.insert_node(
        "Sub Follow",
        NodeBody::Transform(TransformOp::Follow { voice_lead: false }),
    )?;
    pipe_main(g, sub_cell, sub_follow)?;
    pipe_side(g, harmony, sub_follow)?;
    let sub_folded = g.insert_node(
        "Sub Fold",
        NodeBody::Transform(TransformOp::Fold {
            low_midi: 36,
            high_midi: 48,
        }),
    )?;
    pipe_main(g, sub_follow, sub_folded)?;
    let warm_sub = vel_branch(g, "Warm Sub", sub_folded, 0.44)?;
    synths.bass.wire_events(g, warm_sub)?;

    // 9. Club Kick patterns (`Kick 4x4` + 4-bar `Kick Build`)
    let kick_4x4 = g.insert_node(
        "Kick 4x4",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: [0_u16, 4, 8, 12]
                .into_iter()
                .map(|s| trig_span(s, 0.98, 0.9))
                .collect(),
            ..NotesSpec::default()
        }),
    )?;
    synths.kick.wire_events(g, kick_4x4)?;

    let mut kb_evs = Vec::new();
    for bar in 0..2_u16 {
        for s in [0_u16, 4, 8, 12] {
            kb_evs.push(trig_span(bar * 16 + s, 0.98 * 0.94, 0.9));
        }
    }
    for s in (0..16_u16).step_by(2) {
        let vel = if s % 4 == 0 { 0.96 } else { 0.82 } * 0.94;
        kb_evs.push(trig_span(32 + s, vel, 0.85));
    }
    for s in [0_u16, 4] {
        kb_evs.push(trig_span(48 + s, 0.96 * 0.94, 0.9));
    }
    let kick_build = g.insert_node(
        "Kick Build",
        NodeBody::Notes(NotesSpec {
            length_bars: 4,
            events: kb_evs,
            ..NotesSpec::default()
        }),
    )?;
    synths.kick.wire_events(g, kick_build)?;

    // 10. EDM Kit layers
    // 10a. Swung + Degrade Closed Hats
    let ch_base = g.insert_node(
        "Hats Base",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: (0..16_u16)
                .filter(|s| s % 4 != 2)
                .map(|s| {
                    let vel = match s % 4 {
                        0 => 0.42,
                        1 => 0.56,
                        _ => 0.68,
                    };
                    midi_span(s, drum_midi::CH, vel, 0.45)
                })
                .collect(),
            ..NotesSpec::default()
        }),
    )?;
    let ch_swung = g.insert_node(
        "Hats Swing",
        NodeBody::Transform(TransformOp::Swing { amount: 0.14 }),
    )?;
    pipe_main(g, ch_base, ch_swung)?;
    let live_hats_core = g.insert_node(
        "Live Hats Core",
        NodeBody::Transform(TransformOp::Degrade {
            prob: 0.90,
            seed: 42,
        }),
    )?;
    pipe_main(g, ch_swung, live_hats_core)?;
    let live_hats_soft = vel_branch(g, "Live Hats Soft", live_hats_core, 0.78)?;
    let live_hats_med = vel_branch(g, "Live Hats Med", live_hats_core, 0.84)?;
    let live_hats_drop = vel_branch(g, "Live Hats Drop", live_hats_core, 0.98)?;
    let live_hats_full = vel_branch(g, "Live Hats", live_hats_core, 1.0)?;
    for n in [
        live_hats_soft,
        live_hats_med,
        live_hats_drop,
        live_hats_full,
    ] {
        synths.edm_kit.wire_events(g, n)?;
    }

    // 10b. Driving offbeat Open Hat + crisp choke on following 16th
    let mut oh_events = Vec::with_capacity(8);
    for s in [2_u16, 6, 10, 14] {
        oh_events.push(midi_span(s, drum_midi::OH, 0.86, 1.1));
        oh_events.push(midi_span(s + 1, drum_midi::CH, 0.46, 0.4));
    }
    let open_hat_core = g.insert_node(
        "Offbeat Open Hat Core",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: oh_events,
            ..NotesSpec::default()
        }),
    )?;
    let open_hat_soft = vel_branch(g, "Open Hat Soft", open_hat_core, 0.78)?;
    let open_hat_med = vel_branch(g, "Open Hat Med", open_hat_core, 0.84)?;
    let open_hat_drop = vel_branch(g, "Open Hat Drop", open_hat_core, 0.98)?;
    let open_hat_full = vel_branch(g, "Offbeat Open Hat", open_hat_core, 1.0)?;
    for n in [open_hat_soft, open_hat_med, open_hat_drop, open_hat_full] {
        synths.edm_kit.wire_events(g, n)?;
    }

    // 10c. Syncopated woody Rimshot + Drop `Rim Pan Motion` curve (delta around base -0.30)
    let rim_raw = g.insert_node(
        "Rim Raw",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                midi_span(3, drum_midi::RS, 0.72, 0.5),
                midi_span(10, drum_midi::RS, 0.64, 0.5),
                midi_span(15, drum_midi::RS, 0.78, 0.5),
            ],
            ..NotesSpec::default()
        }),
    )?;
    let rim_core = g.insert_node(
        "Swung Rim Core",
        NodeBody::Transform(TransformOp::Swing { amount: 0.12 }),
    )?;
    pipe_main(g, rim_raw, rim_core)?;
    let rim_soft = vel_branch(g, "Swung Rim Soft", rim_core, 0.78)?;
    let rim_med = vel_branch(g, "Swung Rim Med", rim_core, 0.84)?;
    let rim_drop = vel_branch(g, "Drop Rim", rim_core, 0.98)?;
    let rim_full = vel_branch(g, "Swung Rim", rim_core, 1.0)?;
    for n in [rim_soft, rim_med, rim_drop, rim_full] {
        synths.edm_kit.wire_events(g, n)?;
    }
    // Bipolar norm deltas from base pan `-0.30` (norm 0.35):
    // `-0.38` -> delta -0.04, `+0.22` -> delta +0.26, `-0.24` -> delta +0.03.
    let rim_pan_motion = g.insert_node(
        "Rim Pan Motion",
        NodeBody::Curve(CurveSpec {
            length_steps: 16,
            clock: CurveClock::Section,
            domain: CurveDomain::Bipolar,
            points: hold_points(&[(0, -0.04), (8, 0.26), (14, 0.03)]),
            ..CurveSpec::default()
        }),
    )?;

    // 10d. Soft Backbeat Clap (Tease Lift & Outro, dynamics 0.84)
    let backbeat_clap = g.insert_node(
        "Backbeat Clap",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                midi_span(4, drum_midi::CP, 0.80 * 0.84, 0.9),
                midi_span(12, drum_midi::CP, 0.86 * 0.84, 0.9),
            ],
            ..NotesSpec::default()
        }),
    )?;
    synths.edm_kit.wire_events(g, backbeat_clap)?;

    // 10e. Layered Drop Backbeat (Snare + Clap + ghost) with Every(4) Stereo Tom Turnaround
    let drop_backbeat_base = g.insert_node(
        "Drop Backbeat Base",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                midi_chord_span(4, &[drum_midi::SD, drum_midi::CP], 0.95, 1.0),
                midi_chord_span(12, &[drum_midi::SD, drum_midi::CP], 0.98, 1.0),
                midi_span(15, drum_midi::SD, 0.36, 0.5),
            ],
            ..NotesSpec::default()
        }),
    )?;
    let tom_fill = g.insert_node(
        "Tom Fill",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![
                midi_chord_span(4, &[drum_midi::SD, drum_midi::CP], 0.94, 1.0),
                midi_span(10, drum_midi::HT, 0.82, 0.7),
                midi_chord_span(12, &[drum_midi::SD, drum_midi::CP], 0.96, 1.0),
                midi_span(13, drum_midi::HT, 0.78, 0.6),
                midi_span(14, drum_midi::LT, 0.88, 0.8),
                midi_span(15, drum_midi::LT, 0.94, 0.9),
            ],
            ..NotesSpec::default()
        }),
    )?;
    let drop_backbeat_core = g.insert_node(
        "Drop Kit Backbeat Core",
        NodeBody::Transform(TransformOp::Every {
            period: 4,
            cycle_hit: 4,
            op: Box::new(TransformOp::Velocity { scale: 1.0 }),
        }),
    )?;
    pipe_main(g, drop_backbeat_base, drop_backbeat_core)?;
    pipe_side(g, tom_fill, drop_backbeat_core)?;
    let drop_backbeat_98 = vel_branch(g, "Drop Kit Backbeat", drop_backbeat_core, 0.98)?;
    let drop_backbeat_full = vel_branch(g, "Climax Kit Backbeat", drop_backbeat_core, 1.0)?;
    synths.edm_kit.wire_events(g, drop_backbeat_98)?;
    synths.edm_kit.wire_events(g, drop_backbeat_full)?;

    // 10f. Crash Impacts & Silvery Climax Ride
    let drop_crash_core = g.insert_node(
        "Drop Crash Core",
        NodeBody::Notes(NotesSpec {
            length_bars: 4,
            events: vec![midi_span(0, drum_midi::CB_OR_CR, 0.94, 4.0)],
            ..NotesSpec::default()
        }),
    )?;
    let drop_crash_med = vel_branch(g, "Outro Crash", drop_crash_core, 0.84)?;
    let drop_crash_98 = vel_branch(g, "Drop Crash", drop_crash_core, 0.98)?;
    let drop_crash_full = vel_branch(g, "Climax Crash", drop_crash_core, 1.0)?;
    for n in [drop_crash_med, drop_crash_98, drop_crash_full] {
        synths.edm_kit.wire_events(g, n)?;
    }

    let release_crash = g.insert_node(
        "Release Crash",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: vec![midi_span(0, drum_midi::CB_OR_CR, 0.84 * 0.88, 4.0)],
            ..NotesSpec::default()
        }),
    )?;
    synths.edm_kit.wire_events(g, release_crash)?;

    let climax_ride = g.insert_node(
        "Climax Ride",
        NodeBody::Notes(NotesSpec {
            length_bars: 1,
            events: (0..16_u16)
                .step_by(2)
                .map(|s| {
                    let vel = if s % 4 == 2 { 0.88 } else { 0.58 };
                    midi_span(s, drum_midi::CY_OR_RD, vel, 1.2)
                })
                .collect(),
            ..NotesSpec::default()
        }),
    )?;
    synths.edm_kit.wire_events(g, climax_ride)?;

    // 10g. Festival 4-bar EDM Snare Build with `Shape(Crescendo)` + `Lock(SD Pitch)` + `Lock(SD Cutoff)`
    let mut sb_events = Vec::new();
    // Bar 1 (0..16): quarters SD+CP
    for (s, vel) in [(0_u16, 0.82), (4, 0.84), (8, 0.88), (12, 0.90)] {
        sb_events.push(midi_chord_span(
            s,
            &[drum_midi::SD, drum_midi::CP],
            vel,
            0.85,
        ));
    }
    // Bar 2 (16..32): 8ths heavy
    for (off, vel, layered) in [
        (0_u16, 0.84, true),
        (2, 0.72, false),
        (4, 0.86, true),
        (6, 0.74, false),
        (8, 0.88, true),
        (10, 0.76, false),
        (12, 0.92, true),
        (14, 0.80, false),
    ] {
        if layered {
            sb_events.push(midi_chord_span(
                16 + off,
                &[drum_midi::SD, drum_midi::CP],
                vel,
                0.85,
            ));
        } else {
            sb_events.push(midi_span(16 + off, drum_midi::SD, vel, 0.85));
        }
    }
    // Bar 3 (32..48): 16ths heavy
    for s in 0..16_u16 {
        if s % 4 == 0 {
            sb_events.push(midi_chord_span(
                32 + s,
                &[drum_midi::SD, drum_midi::CP],
                0.94,
                0.85,
            ));
        } else {
            sb_events.push(midi_span(32 + s, drum_midi::SD, 0.78, 0.85));
        }
    }
    // Bar 4 Q1 (48..52): accelerating 16ths
    sb_events.push(midi_chord_span(
        48,
        &[drum_midi::SD, drum_midi::CP],
        0.96,
        0.85,
    ));
    sb_events.push(midi_span(49, drum_midi::SD, 0.82, 0.85));
    sb_events.push(midi_span(50, drum_midi::SD, 0.86, 0.85));
    sb_events.push(midi_span(51, drum_midi::SD, 0.90, 0.85));
    // Bar 4 Q2 (52..56): 32nd-note ratchet roll
    for (s, vel) in [(52_u16, 0.90), (53, 0.93), (54, 0.96), (55, 1.00)] {
        let mut hit = midi_span(s, drum_midi::SD, vel, 1.0);
        hit.ratchet = 2;
        sb_events.push(hit);
    }
    // Bar 4 Q3 (56..60): 1-beat pre-drop breath (silence)
    // Bar 4 Q4 (60..64): tom/snare/clap drop turnaround fill
    sb_events.push(midi_chord_span(
        60,
        &[drum_midi::HT, drum_midi::SD],
        0.92,
        0.85,
    ));
    sb_events.push(midi_chord_span(
        62,
        &[drum_midi::LT, drum_midi::SD],
        0.96,
        0.85,
    ));
    sb_events.push(midi_chord_span(
        63,
        &[drum_midi::SD, drum_midi::CP],
        1.00,
        0.85,
    ));

    let snare_build_raw = g.insert_node(
        "Snare Build Raw",
        NodeBody::Notes(NotesSpec {
            length_bars: 4,
            events: sb_events,
            ..NotesSpec::default()
        }),
    )?;
    let crescendo = g.insert_node(
        "Crescendo",
        NodeBody::Curve(CurveSpec {
            length_steps: 64,
            clock: CurveClock::Section,
            domain: CurveDomain::Unipolar,
            points: lin_points(&[
                (0, 0.58),
                (16, 0.70),
                (32, 0.82),
                (48, 0.92),
                (55, 1.00),
                (56, 0.95),
                (60, 0.98),
                (63, 1.00),
            ]),
            ..CurveSpec::default()
        }),
    )?;
    let snare_shaped = g.insert_node("Snare Crescendo", NodeBody::Transform(TransformOp::Shape))?;
    pipe_main(g, snare_build_raw, snare_shaped)?;
    pipe_side(g, crescendo, snare_shaped)?;
    let snare_vel = vel_branch(g, "Snare Build Vel", snare_shaped, 0.98)?;

    let sd_pitch_rise = g.insert_node(
        "Snare Pitch Rise",
        NodeBody::Curve(CurveSpec {
            length_steps: 64,
            clock: CurveClock::Section,
            domain: CurveDomain::Unipolar,
            points: vec![
                CurvePoint {
                    step_pos: 0.0,
                    value: coarse_norm(0.0),
                    shape: SegmentShape::Linear,
                },
                CurvePoint {
                    step_pos: 32.0,
                    value: coarse_norm(2.4),
                    shape: SegmentShape::Linear,
                },
                CurvePoint {
                    step_pos: 48.0,
                    value: coarse_norm(5.76),
                    shape: SegmentShape::Linear,
                },
                CurvePoint {
                    step_pos: 55.0,
                    value: coarse_norm(12.0),
                    shape: SegmentShape::Hold,
                },
                CurvePoint {
                    step_pos: 56.0,
                    value: coarse_norm(0.0),
                    shape: SegmentShape::Linear,
                },
                CurvePoint {
                    step_pos: 63.0,
                    value: coarse_norm(0.0),
                    shape: SegmentShape::Hold,
                },
            ],
            ..CurveSpec::default()
        }),
    )?;
    let sd_cutoff_rise = g.insert_node(
        "Snare Filter Rise",
        NodeBody::Curve(CurveSpec {
            length_steps: 64,
            clock: CurveClock::Section,
            domain: CurveDomain::Unipolar,
            points: lin_points(&[
                (0, cutoff_norm(4_200.0)),
                (48, cutoff_norm(14_000.0)),
                (55, cutoff_norm(18_500.0)),
                (63, cutoff_norm(16_500.0)),
            ]),
            ..CurveSpec::default()
        }),
    )?;
    let snare_pitched = g.insert_node(
        "Snare Pitch Lock",
        NodeBody::Transform(TransformOp::Lock {
            target: ParamTarget::node(synths.edm_kit.sd.sampler, SAMPLER_COARSE),
        }),
    )?;
    pipe_main(g, snare_vel, snare_pitched)?;
    pipe_side(g, sd_pitch_rise, snare_pitched)?;
    let snare_build = g.insert_node(
        "EDM Snare Build",
        NodeBody::Transform(TransformOp::Lock {
            target: ParamTarget::node(synths.edm_kit.sd.filter, FILTER_CUTOFF),
        }),
    )?;
    pipe_main(g, snare_pitched, snare_build)?;
    pipe_side(g, sd_cutoff_rise, snare_build)?;
    synths.edm_kit.wire_events(g, snare_build)?;

    // 11. Euclidean(5, 16, 2) Percussion with Seeded pitch contour (`Tech Perc`)
    let perc_euclid = g.insert_node(
        "Perc Euclid",
        NodeBody::Euclidean(EuclidSpec {
            pulses: 5,
            steps: 16,
            rotate: 2,
            pitch: PitchSpec::Trigger,
            velocity: 0.78 * 0.94,
            accent: 0.0,
            gate: 0.65,
            ..EuclidSpec::default()
        }),
    )?;
    let perc_pitch = g.insert_node(
        "Perc Pitch",
        NodeBody::Curve(CurveSpec {
            length_steps: 16,
            clock: CurveClock::Section,
            domain: CurveDomain::Degrees,
            points: Vec::new(),
            seed: Some(CurveSeed {
                seed: 707,
                min: 0.0,
                max: 7.0,
            }),
        }),
    )?;
    let euclid_perc = g.insert_node(
        "Euclid Perc",
        NodeBody::Transform(TransformOp::SamplePitch { offset_degrees: 7 }),
    )?;
    pipe_main(g, perc_euclid, euclid_perc)?;
    pipe_side(g, perc_pitch, euclid_perc)?;
    synths.perc.wire_events(g, euclid_perc)?;

    // 12. FX Sweep phrases (`Build Riser` + `Drop Impact`)
    let fx_riser = g.insert_node(
        "Build Riser",
        NodeBody::Notes(NotesSpec {
            length_bars: 8,
            events: vec![deg_span(0, 8, 0.90, 64.0), deg_span(64, 8, 0.92, 55.0)],
            ..NotesSpec::default()
        }),
    )?;
    let fx_impact = g.insert_node(
        "Drop Impact",
        NodeBody::Notes(NotesSpec {
            length_bars: 4,
            events: vec![deg_span(0, 1, 0.96, 30.0)],
            ..NotesSpec::default()
        }),
    )?;
    synths.fx_sweep.wire_events(g, fx_riser)?;
    synths.fx_sweep.wire_events(g, fx_impact)?;

    // 13. 64-Bar Song-Clock Automation Curves (1024-step emotional arcs)
    let filter_lift_arc = g.insert_node(
        "Filter Lift Arc",
        NodeBody::Curve(CurveSpec {
            length_steps: 1024,
            clock: CurveClock::Song,
            domain: CurveDomain::Unipolar,
            points: lin_points(&[
                (0, 0.18),
                (112, 0.32),
                (128, 0.28),
                (240, 0.40),
                (256, 0.40),
                (368, 0.90),
                (376, 0.96),
                (383, 0.88),
                (384, 0.88),
                (504, 0.94),
                (512, 0.16),
                (624, 0.30),
                (640, 0.36),
                (752, 0.94),
                (760, 0.98),
                (767, 0.96),
                (768, 0.96),
                (888, 1.00),
                (896, 0.56),
                (992, 0.22),
                (1023, 0.12),
            ]),
            ..CurveSpec::default()
        }),
    )?;

    let drop_wash_arc = g.insert_node(
        "Drop Wash Arc",
        NodeBody::Curve(CurveSpec {
            length_steps: 1024,
            clock: CurveClock::Song,
            domain: CurveDomain::Unipolar,
            points: lin_points(&[
                (0, 0.32),
                (120, 0.18),
                (128, 0.24),
                (256, 0.20),
                (320, 0.48),
                (374, 0.94),
                (382, 0.96),
                (384, 0.08),
                (504, 0.22),
                (512, 0.60),
                (636, 0.44),
                (640, 0.26),
                (720, 0.58),
                (758, 0.98),
                (766, 1.00),
                (768, 0.08),
                (888, 0.22),
                (896, 0.44),
                (960, 0.68),
                (1023, 0.78),
            ]),
            ..CurveSpec::default()
        }),
    )?;

    let gate_pump_arc = g.insert_node(
        "Gate Pump Arc",
        NodeBody::Curve(CurveSpec {
            length_steps: 1024,
            clock: CurveClock::Song,
            domain: CurveDomain::Unipolar,
            points: lin_points(&[
                (0, 0.0),
                (639, 0.0),
                (640, 0.26),
                (728, 0.62),
                (756, 0.42),
                (760, 0.0),
                (768, 0.0),
                (1023, 0.0),
            ]),
            ..CurveSpec::default()
        }),
    )?;

    let sweep_cutoff_arc = g.insert_node(
        "Sweep Cutoff Arc",
        NodeBody::Curve(CurveSpec {
            length_steps: 1024,
            clock: CurveClock::Song,
            domain: CurveDomain::Unipolar,
            points: lin_points(&[
                (0, 0.20),
                (256, 0.20),
                (320, 0.48),
                (374, 0.96),
                (376, 0.88),
                (383, 0.95),
                (384, 0.95),
                (416, 0.16),
                (448, 0.14),
                (511, 0.86),
                (512, 0.86),
                (544, 0.14),
                (576, 0.14),
                (640, 0.22),
                (704, 0.54),
                (758, 0.98),
                (760, 0.90),
                (767, 0.96),
                (768, 0.96),
                (802, 0.16),
                (832, 0.14),
                (1023, 0.14),
            ]),
            ..CurveSpec::default()
        }),
    )?;

    // Bipolar pitch offset in units of 48 semitones (`amount = 0.5` onto `Semitones(-48..48)` adds exact st).
    let sweep_pitch_arc = g.insert_node(
        "Sweep Pitch Arc",
        NodeBody::Curve(CurveSpec {
            length_steps: 1024,
            clock: CurveClock::Song,
            domain: CurveDomain::Bipolar,
            points: lin_points(&[
                (0, 0.0),
                (256, 0.0),
                (320, 5.76 / 48.0),
                (375, 24.0 / 48.0),
                (383, 0.0),
                (384, 0.0),
                (416, -12.0 / 48.0),
                (448, -12.0 / 48.0),
                (511, 0.0),
                (512, 0.0),
                (544, -12.0 / 48.0),
                (640, 0.0),
                (704, 7.68 / 48.0),
                (759, 24.0 / 48.0),
                (767, 0.0),
                (768, 0.0),
                (802, -12.0 / 48.0),
                (1023, -12.0 / 48.0),
            ]),
            ..CurveSpec::default()
        }),
    )?;

    let sweep_gain_arc = g.insert_node(
        "Sweep Gain Arc",
        NodeBody::Curve(CurveSpec {
            length_steps: 1024,
            clock: CurveClock::Song,
            domain: CurveDomain::Unipolar,
            points: lin_points(&[
                (0, 0.00),
                (255, 0.00),
                (256, 0.14),
                (320, 0.38),
                (374, 0.70),
                (376, 0.16),
                (383, 0.00),
                (384, 0.68),
                (390, 0.32),
                (398, 0.12),
                (408, 0.03),
                (416, 0.00),
                (448, 0.00),
                (511, 0.00),
                (512, 0.46),
                (518, 0.22),
                (528, 0.07),
                (540, 0.00),
                (576, 0.00),
                (639, 0.00),
                (640, 0.16),
                (704, 0.42),
                (758, 0.74),
                (760, 0.18),
                (767, 0.00),
                (768, 0.66),
                (774, 0.30),
                (782, 0.10),
                (792, 0.02),
                (800, 0.00),
                (832, 0.00),
                (1023, 0.00),
            ]),
            ..CurveSpec::default()
        }),
    )?;

    Ok(AfterglowPatterns {
        gate_pulse,
        lush_pad,
        drop_stabs,
        arp_shimmer,
        arp_32nd_lift,
        hook_tease,
        hook_drop,
        hook_climax,
        bell_shimmer,
        warm_sub,
        rolling_bass,
        rolling_bass_tease,
        kick_4x4,
        kick_build,
        live_hats_soft,
        live_hats_med,
        live_hats_drop,
        live_hats_full,
        open_hat_soft,
        open_hat_med,
        open_hat_drop,
        open_hat_full,
        rim_soft,
        rim_med,
        rim_drop,
        rim_full,
        rim_pan_motion,
        backbeat_clap,
        drop_backbeat_98,
        drop_backbeat_full,
        drop_crash_med,
        drop_crash_98,
        drop_crash_full,
        release_crash,
        climax_ride,
        snare_build,
        euclid_perc,
        fx_riser,
        fx_impact,
        filter_lift_arc,
        drop_wash_arc,
        gate_pump_arc,
        sweep_cutoff_arc,
        sweep_pitch_arc,
        sweep_gain_arc,
    })
}
