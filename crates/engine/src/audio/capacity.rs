//! Device-free capacity measurements combine the private render loop with
//! the controller and project codec only inside the engine test binary.
mod fixtures;
mod report;

use super::{engine::Engine, shared::Shared};
use crate::test_heap::{assert_no_heap_operations, retained};
use anyhow::{ensure, Context, Result};
use cadence_app::{Action, App};
use cadence_core::{
    dsp::StereoSignalMeter,
    filter_patterns::{CompiledFilterPattern, FilterGrooveCatalog},
    material::Project,
    mixer::{LiveFlags, OutParam, RackRef},
    params::ParamRef,
    runtime::{AudioSnapshot, SampleBank},
    score::ScoreWindow,
};
use fixtures::Parts;
use std::{
    hint::black_box,
    path::Path,
    sync::{atomic::Ordering, Arc},
    time::{Duration, Instant},
};

const ROOT: &str = env!("CADENCE_WORKSPACE_DIR");

struct Session {
    name: &'static str,
    project: Project,
    flags: LiveFlags,
    start: u64,
    samples: SampleBank,
    grooves: Arc<[CompiledFilterPattern]>,
}

impl Session {
    fn new(name: &'static str, project: Project) -> Self {
        Self {
            name,
            project,
            start: 0,
            flags: LiveFlags::default(),
            samples: vec![],
            grooves: FilterGrooveCatalog::default().compiled_bank(),
        }
    }

    fn compile(&self) -> Result<ScoreWindow> {
        self.project
            .compile_with_grooves(&self.flags, &[], Arc::clone(&self.grooves))
    }

    fn prepare(&self, rate: u32) -> Result<(Engine, Preparation)> {
        let compile = median(7, || self.compile())?;
        let (score, score_bytes) = retained(|| self.compile());
        let score = score?;
        let start = Instant::now();
        let (engine, engine_bytes) = retained(|| {
            let shared = Shared::new_arc();
            shared.playing.store(true, Ordering::Release);
            Engine::new_at_step(score, self.samples.clone(), rate, self.start, shared)
        });
        Ok((
            engine,
            Preparation {
                compile,
                init: start.elapsed(),
                score_bytes,
                engine_bytes,
            },
        ))
    }

    fn editor(&self, rate: u32) -> Result<(Duration, Duration)> {
        let mut app = App::new_in_memory_with_flags(
            self.project.clone(),
            self.flags.clone(),
            Path::new(ROOT).join("capacity.json"),
        )?;
        app.apply(Action::Play { playing: true })?;
        let rack = self
            .project
            .voice_racks()
            .next()
            .context("Need an instrument for the fader measurement")?;
        let address = ParamRef::Out {
            rack: RackRef::Rack(rack.id),
            param: OutParam::Gain,
        };
        let mut i = 0;
        let mut change = || {
            i += 1;
            app.apply(Action::SetParam {
                address,
                value: 0.033 + i as f32 * 0.0001,
            })
        };
        change()?;
        change()?;
        let edit = median(13, change)?;
        let mut snapshot = AudioSnapshot {
            playing: true,
            absolute_step: self.start,
            sample_rate: rate,
            ..Default::default()
        };
        let mut draw = || {
            snapshot.absolute_step += 1;
            Ok(app.frame_view(&snapshot, ""))
        };
        draw()?;
        draw()?;
        Ok((edit, median(60, draw)?))
    }
}

struct Preparation {
    compile: Duration,
    init: Duration,
    score_bytes: isize,
    engine_bytes: isize,
}

fn median<T>(count: usize, mut f: impl FnMut() -> Result<T>) -> Result<Duration> {
    let mut elapsed = Vec::with_capacity(count);
    for _ in 0..count {
        let start = Instant::now();
        let value = black_box(f()?);
        elapsed.push(start.elapsed());
        drop(value);
    }
    elapsed.sort_unstable();
    Ok(elapsed[count / 2])
}

#[derive(Clone, Copy)]
struct Window {
    rate: u32,
    frames: usize,
    blocks: usize,
    warmup: usize,
}

impl Window {
    fn new(rate: u32, frames: usize, seconds: u32) -> Self {
        let blocks = (rate as usize * seconds as usize + frames / 2) / frames;
        Self {
            rate,
            frames,
            blocks,
            warmup: rate as usize / 4 / frames,
        }
    }

    fn budget(self) -> Duration {
        Duration::from_secs_f64(self.frames as f64 / f64::from(self.rate))
    }

    fn play(self, engine: &mut Engine) -> Result<Run> {
        let mut buffer = vec![[0.; 2]; self.frames];
        let mut timings = Vec::with_capacity(self.blocks);
        let mut audio = Vec::with_capacity(self.blocks * self.frames);
        assert_no_heap_operations(|| {
            for _ in 0..self.warmup {
                engine.render_block(&mut buffer);
            }
            for _ in 0..self.blocks {
                let start = Instant::now();
                engine.render_block(black_box(&mut buffer));
                timings.push(start.elapsed());
                audio.extend_from_slice(&buffer);
            }
        });
        let signal = StereoSignalMeter::from_frames(&audio);
        ensure!(
            !signal.non_finite() && signal.peak().into_iter().any(|p| p > 0.),
            "Non-finite or silent passage"
        );
        let (racks, _) = engine.collect_render_telemetry();
        ensure!(
            !racks.iter().any(|r| r.non_finite),
            "Non-finite rack signal"
        );
        Ok(Run {
            audio,
            timings,
            signal,
        })
    }
}

struct Run {
    audio: Vec<[f32; 2]>,
    timings: Vec<Duration>,
    signal: StereoSignalMeter,
}

fn identical(first: &[[f32; 2]], next: &[[f32; 2]]) -> bool {
    first.len() == next.len()
        && first
            .iter()
            .zip(next)
            .all(|(a, b)| a.map(f32::to_bits) == b.map(f32::to_bits))
}

fn committed_song() -> Result<Session> {
    fixtures::song(
        "signal-garden",
        &Path::new(ROOT).join("examples/material-lab/project.json"),
        0,
    )
}

#[test]
fn a_sign_bit_change_is_not_an_identical_render() {
    assert!(!identical(&[[0., 0.]], &[[0., -0.]]));
}

#[test]
fn adding_idle_instruments_preserves_the_playing_part() -> Result<()> {
    let window = Window {
        blocks: 128,
        warmup: 0,
        ..Window::new(48_000, 128, 1)
    };
    let render = |racks| -> Result<_> {
        let session = Parts::dry(racks, 1).session("idle");
        let (mut engine, _) = session.prepare(window.rate)?;
        Ok(window.play(&mut engine)?.audio)
    };
    assert!(identical(&render(1)?, &render(16)?));
    Ok(())
}

#[test]
fn the_routed_workload_reaches_every_strip_and_repeats_exactly() -> Result<()> {
    let session = Parts::routed(32).session("routed32");
    let window = Window {
        blocks: 120,
        warmup: 0,
        ..Window::new(48000, 128, 1)
    };
    let play = || -> Result<_> {
        let (mut engine, _) = session.prepare(window.rate)?;
        let run = window.play(&mut engine)?;
        let (racks, _) = engine.collect_render_telemetry();
        assert_eq!(racks.len(), 25);
        assert_eq!(session.compile()?.all_effects().count(), 24);
        for rack in racks {
            assert!(
                rack.output_peak_hold.into_iter().any(|peak| peak > 0.) && !rack.clipped,
                "{}",
                rack.name
            );
        }
        Ok(run.audio)
    };
    assert!(
        identical(&play()?, &play()?),
        "routed audio changed between runs"
    );
    Ok(())
}

#[test]
#[ignore = "release measurements run separately from correctness checks"]
fn report() -> Result<()> {
    report::measure()
}
