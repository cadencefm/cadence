//! Compare control values with the gains heard through two isolated sends.
//! Send A rises as B falls. The same two curves can also be driven by one Macro.
use anyhow::{ensure, Context, Result};
use cadence_core::{
    domain::{Bpm, Velocity},
    material::{
        Lane, LiveFlags, LiveSegment, MacroBinding, MacroControl, Modulation, Node, NodeBody,
        NoteEvent, Placement, Project, TransformOp, ValuePoint, ValueUnit,
    },
    mixer::{MixerParamTarget, Rack, RackRef, RackSend},
    params::{ParamRef, ValueMode},
    rack::{module_sample_key, RackPatch, RackZone},
    runtime::SampleBank,
    sampler::{SampleData, SampleMetadata},
    score::ScoreWindow,
};
use cadence_engine::audio::render_schedule_f32;
use clap::Parser;
use std::sync::Arc;

#[derive(Parser)]
/// Measure a complementary send pair through the production compiler and renderer.
struct Options {
    /// Print per-frame CSV for one second at 48 kHz instead of the summary.
    #[arg(long)]
    trace: bool,
}

const LEFT: MixerParamTarget = MixerParamTarget::Send {
    rack: RackRef::Rack(1),
    target: 2,
};
const RIGHT: MixerParamTarget = MixerParamTarget::Send {
    rack: RackRef::Rack(1),
    target: 3,
};
const FRAMES_PER_SECOND: [u32; 4] = [44100, 48000, 96000, 192000];

#[derive(Clone, Copy, Debug)]
enum Path {
    Direct,
    Macro,
}
#[derive(Clone, Copy, Debug)]
enum Shape {
    Hold,
    Ramp,
    DoubleHold,
    DoubleRamp,
    ThreeHalves,
    Nested,
}
type Points = &'static [(u32, f32)];
type Scales = &'static [(u16, u16)];

impl Shape {
    fn source(self) -> (ValueMode, u32, Points, Scales) {
        use ValueMode::{Hold, Ramp};
        match self {
            Self::Hold => (Hold, 8, &[(0, 0.), (4, 1.), (6, 0.)], &[]),
            Self::Ramp => (Ramp, 8, &[(0, 0.), (4, 0.), (5, 1.), (6, 1.), (7, 0.)], &[]),
            Self::DoubleHold => (Hold, 2, &[(0, 0.), (1, 1.)], &[(2, 1)]),
            Self::DoubleRamp => (Ramp, 2, &[(0, 0.), (1, 1.)], &[(2, 1)]),
            Self::ThreeHalves => (Hold, 2, &[(0, 0.), (1, 1.)], &[(3, 2)]),
            Self::Nested => (Ramp, 2, &[(0, 0.), (1, 1.)], &[(16, 1); 4]),
        }
    }
}
fn route(project: &mut Project, shape: Shape, target: ParamRef, inverted: bool) -> u64 {
    let (mode, period, values, scales) = shape.source();
    let mut id = project.nodes.len() as u64 + 1;
    let points = values
        .iter()
        .map(|&(step, value)| ValuePoint {
            step,
            value: if inverted { 1. - value } else { value },
        })
        .collect();
    project.nodes.push(Node::named(
        id,
        format!("Send {id}"),
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period,
            mode,
            points,
        },
    ));
    for &(num, den) in scales {
        id += 1;
        project.nodes.push(Node::named(
            id,
            format!("Clock {id}"),
            NodeBody::Apply {
                main: id - 1,
                side: vec![],
                op: TransformOp::TimeScale { num, den },
                bypassed: false,
            },
        ));
    }
    project.modulations.push(Modulation {
        id,
        target,
        node: id,
        name: format!("Route {id}"),
    });
    id
}
fn passage() -> Result<Project> {
    let mut project = Project::empty();
    project.bpm = Bpm::new(120.)?;
    project.master.out.gain = 1.;
    let mut patch = RackPatch::default_sampler();
    patch.panel_pins.clear();
    patch.zones = vec![RackZone::sample_pad(1, "Pulse", 60, "./pulse.wav")];
    let mut voice = Rack::voice(1, "Pulse", patch);
    for (id, pan, name) in [(2, -1., "Left"), (3, 1., "Right")] {
        voice.out.sends.push(RackSend {
            target: id,
            amount: 1.,
        });
        let mut ret = Rack::return_rack(id, name);
        ret.out.pan = pan;
        project.racks.push(ret);
    }
    project.racks.insert(0, voice);
    let hit = NoteEvent::midi(0, 60).with_velocity(Velocity::MAX);
    project.nodes.push(Node::named(
        1,
        "Tone",
        NodeBody::Notes {
            length_steps: 16,
            events: vec![hit],
        },
    ));
    let mut lane = Lane::new(1, "Pulse", 1);
    lane.placements.push(Placement::new(1, 1, 0, 16));
    project.lanes.push(lane);
    Ok(project)
}

fn drive(project: &mut Project, shape: Shape, path: Path) -> u64 {
    match path {
        Path::Direct => {
            let id = route(project, shape, LEFT.into(), false);
            route(project, shape, RIGHT.into(), true);
            id
        }
        Path::Macro => {
            let mut mac = MacroControl::new(0, "Crossfade");
            mac.bindings.push(MacroBinding::new(LEFT.into(), 0., 1.));
            mac.bindings.push(MacroBinding::new(RIGHT.into(), 1., 0.));
            project.macros.push(mac);
            route(project, shape, ParamRef::Macro { index: 0 }, false)
        }
    }
}

fn isolated() -> LiveFlags {
    LiveFlags {
        solo_racks: [2, 3].into_iter().collect(),
        ..Default::default()
    }
}

fn bank(rate: u32) -> SampleBank {
    // A bipolar carrier never crosses zero on a sample. Leave a tail so
    // the sampler's end fade cannot affect the measurement interval.
    let frames = rate as usize + 1024;
    let left = (0..frames)
        .map(|i| if i % 64 < 32 { 0.25 } else { -0.25 })
        .collect();
    vec![(
        module_sample_key(1, 1, 1),
        Arc::new(SampleData {
            path_label: "./pulse.wav".into(),
            resolved_path: "./pulse.wav".into(),
            name: "Pulse".into(),
            sample_rate: rate,
            channels: 1,
            frames,
            left,
            right: None,
            peaks: Box::default(),
            meta: SampleMetadata::default(),
        }),
    )]
}

fn render(score: &ScoreWindow, bank: &SampleBank, rate: u32) -> Result<Vec<[f32; 2]>> {
    let (report, frames) = render_schedule_f32(&[(0, score)], 0, 8, bank.clone(), rate)?;
    ensure!(
        frames.len() == rate as usize
            && report
                .racks
                .iter()
                .all(|rack| !rack.clipped && !rack.non_finite),
        "invalid render at {rate} Hz"
    );
    Ok(frames)
}

fn measured(
    score: &ScoreWindow,
    bank: &SampleBank,
    rate: u32,
    reference: &[[f32; 2]],
) -> Result<Vec<[f32; 2]>> {
    let mut frames = render(score, bank, rate)?;
    for (frame, base) in frames.iter_mut().zip(reference) {
        for (value, denominator) in frame.iter_mut().zip(base) {
            ensure!(denominator.abs() > 0.01, "missing reference carrier");
            *value /= denominator;
            ensure!(value.is_finite(), "invalid send measurement");
        }
    }
    Ok(frames)
}

fn peak_error(a: &[[f32; 2]], b: &[[f32; 2]]) -> f32 {
    a.iter()
        .flatten()
        .zip(b.iter().flatten())
        .map(|(x, y)| (x - y).abs())
        .fold(0., f32::max)
}

fn shape_check(shape: Shape, path: Path) -> Result<()> {
    let mut project = passage()?;
    let source = drive(&mut project, shape, path);
    let flags = isolated();
    let score = project.compile_with_flags(&flags)?;
    let live = project.compile_live_steps_with_audition(
        &flags,
        1,
        4,
        &[LiveSegment {
            from: 0,
            song: &project,
            flags: &flags,
            active: &[],
            timeline: None,
            audition: None,
            live_values: &[],
        }],
        None,
    )?;
    let mut errors = [0f32; 3];
    // The physical seam is at 4 in this four-slot ring. Include two
    // consecutive steps straddling it, and an interior turn at high rates.
    let mut probes: Vec<_> = (0..2048).map(|i| 3. + f64::from(i) / 1024.).collect();
    probes.extend([4. - 1e-8, 4. + 1e-8, 4. + 1. / 65536., 4. + 2. / 3.]);
    for t in probes {
        let expected = project.value_at(source, t)?;
        for (index, target, value) in [(0, LEFT, expected), (1, RIGHT, 1. - expected)] {
            let compiled = score.resolve_mixer_param(target, t);
            let ring = live.resolve_mixer_param(target, t);
            ensure!(
                value.is_finite() && compiled.is_finite() && ring.is_finite(),
                "non-finite {shape:?} {path:?} at {t}"
            );
            errors[index] = errors[index].max((compiled - value).abs());
            errors[2] = errors[2].max((compiled - ring).abs());
        }
    }
    ensure!(
        errors[2] <= 1e-6,
        "{shape:?} {path:?} live and offline disagree"
    );
    println!(
        "shape {shape:?} {path:?} left={:.7} right={:.7} live_delta={:.7}",
        errors[0], errors[1], errors[2]
    );
    Ok(())
}

fn main() -> Result<()> {
    let options = Options::parse();
    if options.trace {
        println!("rate,shape,frame,source_left,compiled_left,compiled_right,direct_left,direct_right,macro_left,macro_right");
    } else {
        for shape in [
            Shape::Hold,
            Shape::Ramp,
            Shape::DoubleHold,
            Shape::DoubleRamp,
            Shape::ThreeHalves,
            Shape::Nested,
        ] {
            for path in [Path::Direct, Path::Macro] {
                shape_check(shape, path)?;
            }
        }
    }
    for rate in FRAMES_PER_SECOND {
        if options.trace && rate != 48000 {
            continue;
        }
        let project = passage()?;
        let bank = bank(rate);
        let reference = render(&project.compile_with_flags(&isolated())?, &bank, rate)?;
        let step = project.step_seconds() * f64::from(rate);
        for shape in [
            Shape::Hold,
            Shape::Ramp,
            Shape::DoubleHold,
            Shape::DoubleRamp,
            Shape::ThreeHalves,
        ] {
            let mut direct = project.clone();
            let source = drive(&mut direct, shape, Path::Direct);
            let score = direct.compile_with_flags(&isolated())?;
            let mut group = project.clone();
            drive(&mut group, shape, Path::Macro);
            let a = measured(&score, &bank, rate, &reference)?;
            let b = measured(
                &group.compile_with_flags(&isolated())?,
                &bank,
                rate,
                &reference,
            )?;
            let delta = peak_error(&a, &b);
            ensure!(delta <= 1e-6, "{shape:?} at {rate} Hz, Macro error {delta}");
            if options.trace {
                for (i, (x, y)) in a.iter().zip(&b).enumerate() {
                    let t = i as f64 / step;
                    let authored = direct.value_at(source, t)?;
                    let left = score.resolve_mixer_param(LEFT, t);
                    let right = score.resolve_mixer_param(RIGHT, t);
                    ensure!(
                        authored.is_finite() && left.is_finite() && right.is_finite(),
                        "non-finite {shape:?} at {t}"
                    );
                    println!(
                        "{rate},{shape:?},{i},{authored},{left},{right},{},{},{},{}",
                        x[0], x[1], y[0], y[1]
                    );
                }
                continue;
            }
            let sum_error = a.iter().map(|[x, y]| (x + y - 1.).abs()).fold(0., f32::max);
            print!("audio {rate} {shape:?} macro_delta={delta:.7} sum_error={sum_error:.7}");
            if matches!(shape, Shape::Hold | Shape::Ramp) {
                let edge = a.len() / 2;
                let start = a
                    .iter()
                    .position(|x| x[0] > 1e-6)
                    .context("no rising edge")?;
                ensure!(start >= edge, "early movement on {shape:?} at {rate} Hz");
                let crossing = |threshold: f32| -> Result<f64> {
                    let i = a
                        .iter()
                        .position(|x| x[0] >= threshold)
                        .context("missing threshold")?;
                    Ok((i as f64 - edge as f64) * 1000. / f64::from(rate))
                };
                print!(
                    " first_frame={:+} t50_ms={:.4} t90_ms={:.4}",
                    start as isize - edge as isize,
                    crossing(0.5)?,
                    crossing(0.9)?
                );
                if matches!(shape, Shape::Ramp) {
                    let err = a[edge..]
                        .iter()
                        .take(step.ceil() as usize)
                        .enumerate()
                        .map(|(i, x)| (x[0] - (i as f64 / step) as f32).abs())
                        .fold(0., f32::max);
                    print!(" ramp_error={err:.7}");
                }
            } else {
                let max = a.iter().map(|x| x[0]).fold(0., f32::max);
                print!(" peak={max:.6}");
                if matches!(shape, Shape::ThreeHalves) {
                    let first = a
                        .iter()
                        .position(|x| x[0] > 1e-6)
                        .context("missing fractional edge")?;
                    let due = (step * 2. / 3.).ceil() as usize;
                    print!(" late_frames={:+}", first as isize - due as isize);
                }
            }
            println!();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_send_recovers_after_extreme_clock_edits_by_undo_or_by_turning_back() -> Result<()> {
        use cadence_app::{Action, App};
        use cadence_core::material::Edit;
        use cadence_formats::project::{parse_document_json, write_document_json};

        let mut song = passage()?;
        let mut main = drive(&mut song, Shape::Ramp, Path::Direct);
        let session =
            |song, flags| App::new_in_memory_with_flags(song, flags, "/virtual/pulse.json".into());
        let mut app = session(song, isolated())?;
        app.apply(Action::Play { playing: true })?;
        let bank = bank(48000);
        let hear = |app: &App| render(app.compiled_project(), &bank, 48000);
        let original = hear(&app)?;
        let mut stages = Vec::new();
        for _ in 0..4 {
            let id = app.project().max_id() + 1;
            let node = Node::named(
                id,
                format!("Speed {id}"),
                NodeBody::Apply {
                    main,
                    side: vec![],
                    op: TransformOp::TimeScale { num: 16, den: 1 },
                    bypassed: false,
                },
            );
            app.apply(Action::Edit {
                edit: Edit::InsertStage { node: node.clone() },
            })?;
            stages.push(node);
            main = id;
            let next = app.transport_next();
            app.advance(1);
            assert_eq!(app.transport_next(), next + 1);
            let changed = hear(&app)?;
            assert!(changed != original);
            assert!(changed.iter().zip(&original).all(|(a, b)| a[1] == b[1]));
        }
        let mut bytes = Vec::new();
        write_document_json(&mut bytes, app.project(), app.flags())?;
        let (project, flags) = parse_document_json(&bytes)?;
        let mut reopened = session(project, flags)?;
        assert!(hear(&reopened)? == hear(&app)?);
        for mut node in stages.into_iter().rev() {
            app.apply(Action::Undo)?;
            let NodeBody::Apply { op, .. } = &mut node.body else {
                unreachable!()
            };
            *op = TransformOp::TimeScale { num: 1, den: 1 };
            reopened.apply(Action::Edit {
                edit: Edit::PutNode { node },
            })?;
        }
        assert!(app.playing());
        assert!(hear(&app)? == original);
        assert!(hear(&reopened)? == original);
        Ok(())
    }

    #[test]
    fn a_direct_hold_overrides_only_its_member_of_a_moving_macro() -> Result<()> {
        let mut project = passage()?;
        drive(&mut project, Shape::Ramp, Path::Macro);
        route(&mut project, Shape::Hold, LEFT.into(), false);
        let score = project.compile_with_flags(&isolated())?;
        for (at, left, right) in [
            (3.99, 0., 1.),
            (4., 1., 1.),
            (4.25, 1., 0.75),
            (4.75, 1., 0.25),
            (5., 1., 0.),
        ] {
            assert!((score.resolve_mixer_param(LEFT, at) - left).abs() < 1e-6);
            assert!((score.resolve_mixer_param(RIGHT, at) - right).abs() < 1e-6);
        }
        Ok(())
    }

    #[test]
    fn a_sustained_note_crosses_between_isolated_returns_on_both_paths() -> Result<()> {
        let rate = 48000;
        let bank = bank(rate);
        let reference = render(&passage()?.compile_with_flags(&isolated())?, &bank, rate)?;
        let crossfade = |path| {
            let mut project = passage()?;
            drive(&mut project, Shape::Ramp, path);
            measured(
                &project.compile_with_flags(&isolated())?,
                &bank,
                rate,
                &reference,
            )
        };
        let direct = crossfade(Path::Direct)?;
        let group = crossfade(Path::Macro)?;
        assert!(peak_error(&direct, &group) <= 1e-6);
        for [left, right] in &direct[..24000] {
            assert!(left.abs() < 1e-6 && (1. - right).abs() < 1e-6);
        }
        let [left, right] = direct[35000];
        assert!((1. - left).abs() < 0.001 && right.abs() < 0.001);
        Ok(())
    }

    #[test]
    fn sustained_voice_gain_and_insert_mix_respond_on_the_written_edge() -> Result<()> {
        use cadence_core::mixer::{EffectDevice, EffectParam};
        use cadence_core::params::RackParam;
        for rate in FRAMES_PER_SECOND {
            let bank = bank(rate);
            for (target, low, high) in [
                (
                    ParamRef::Rack {
                        rack: 1,
                        param: RackParam::Gain,
                    },
                    RackParam::Gain.normalize(-12.),
                    RackParam::Gain.normalize(0.),
                ),
                (
                    ParamRef::Effect {
                        device: 12,
                        param: EffectParam::Mix,
                    },
                    0.,
                    1.,
                ),
            ] {
                let mut project = passage()?;
                if matches!(target, ParamRef::Effect { .. }) {
                    project.racks[0].chain.push(EffectDevice::drive(12));
                }
                let id = route(&mut project, Shape::Hold, target, false);
                let mut listen = |lo, hi| -> Result<Vec<[f32; 2]>> {
                    let node = project.nodes.iter_mut().find(|n| n.id == id).unwrap();
                    let NodeBody::Values { points, .. } = &mut node.body else {
                        unreachable!()
                    };
                    for point in points {
                        point.value = if point.step == 4 { hi } else { lo };
                    }
                    render(&project.compile_with_flags(&isolated())?, &bank, rate)
                };
                let quiet = listen(low, low)?;
                let loud = listen(high, high)?;
                let actual = listen(low, high)?;
                // Compare to stationary renders on both plateaus. The destination
                // can smooth a change but must start reacting at its written time.
                let end = rate as usize;
                let edge = end / 2;
                let back = end * 3 / 4;
                let window = end / 20;
                let first = actual.iter().zip(&quiet).position(|(x, y)| x != y);
                assert_eq!(first, Some(edge), "{target:?} at {rate} Hz");
                let delta = peak_error(&loud[edge..back], &quiet[edge..back]);
                assert!(delta > 0.001);
                let error = |reference: &[[f32; 2]], until: usize| {
                    let range = until - window..until;
                    peak_error(&actual[range.clone()], &reference[range])
                };
                assert!(error(&loud, back) < delta * 0.001);
                assert!(error(&quiet, end) < delta * 0.001);
            }
        }
        Ok(())
    }

    #[test]
    fn written_sends_follow_each_frame_on_both_routes_at_all_rates() -> Result<()> {
        for rate in FRAMES_PER_SECOND {
            let bank = bank(rate);
            let reference = render(&passage()?.compile_with_flags(&isolated())?, &bank, rate)?;
            for shape in [
                Shape::Ramp,
                Shape::DoubleRamp,
                Shape::DoubleHold,
                Shape::ThreeHalves,
            ] {
                for path in [Path::Direct, Path::Macro] {
                    let mut p = passage()?;
                    drive(&mut p, shape, path);
                    let frames =
                        measured(&p.compile_with_flags(&isolated())?, &bank, rate, &reference)?;
                    for (i, [a, b]) in frames.into_iter().enumerate() {
                        let x = i as u64;
                        let sr = u64::from(rate);
                        let expected = match shape {
                            Shape::Ramp => {
                                (1.5 - (8. * x as f64 / sr as f64 - 5.5).abs()).clamp(0., 1.) as f32
                            }
                            Shape::DoubleRamp => {
                                1. - ((16 * x) % (2 * sr)).abs_diff(sr) as f32 / rate as f32
                            }
                            Shape::DoubleHold => ((16 * x / sr) % 2) as f32,
                            Shape::ThreeHalves => ((12 * x / sr) % 2) as f32,
                            _ => unreachable!(),
                        };
                        assert!((a-expected).abs()<1e-6 && (b-(1.-expected)).abs()<1e-6,
                            "{shape:?} {path:?} at {rate} Hz, frame {i}: expected {expected}, heard {a} / {b}");
                    }
                }
            }
        }
        Ok(())
    }
}
