use super::{committed_song, fixtures, identical, Parts, Session, Window, ROOT};
use anyhow::{ensure, Context, Result};
use cadence_core::store::write_atomic_bytes;
use std::{env, fmt::Write, path::Path, process::Command, time::Duration};

const HEADER: &str = "revision,tree,version,build,compiler,os,arch,parallelism,hardware,workload,pass,repeats,start_step,rate_hz,buffer_frames,warmup_buffers,buffers,score_bytes,engine_bytes,compile_ms,init_ms,fader_ms,view_ms,budget_us,mean_us,p99_us,worst_us,worst_block,late,mean_pct,p99_pct,peak_dbfs";

fn command(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn field(value: &str) -> String {
    format!(
        "\"{}\"",
        value.replace(['\n', '\r'], " ").replace('"', "\"\"")
    )
}

fn metadata() -> String {
    let revision = command("git", &["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let dirty = command(
        "git",
        &["status", "--porcelain", "--untracked-files=normal"],
    )
    .map(|status| if status.is_empty() { "clean" } else { "dirty" })
    .unwrap_or("unknown");
    let compiler = command("rustc", &["-V"]).unwrap_or_else(|| "unknown".into());
    let hardware = env::var("CADENCE_CAPACITY_HOST")
        .ok()
        .or_else(|| {
            #[cfg(target_os = "macos")]
            {
                command("sysctl", &["-n", "machdep.cpu.brand_string"])
            }
            #[cfg(target_os = "linux")]
            {
                let bytes =
                    cadence_core::store::read_bounded(Path::new("/proc/cpuinfo"), 1024 * 1024)
                        .ok()?;
                String::from_utf8_lossy(&bytes).lines().find_map(|line| {
                    line.strip_prefix("model name")?
                        .split_once(':')
                        .map(|(_, m)| m.trim().to_owned())
                })
            }
            #[cfg(not(any(target_os = "linux", target_os = "macos")))]
            {
                env::var("PROCESSOR_IDENTIFIER").ok()
            }
        })
        .unwrap_or_else(|| "unknown".into());
    let threads = std::thread::available_parallelism().map_or(0, usize::from);
    format!(
        "{revision},{dirty},{},release-no-default-features,{},{},{},{threads},{}",
        env!("CARGO_PKG_VERSION"),
        field(&compiler),
        env::consts::OS,
        env::consts::ARCH,
        field(&hardware)
    )
}

struct Summary {
    mean: f64,
    p99: Duration,
    worst: Duration,
    worst_block: usize,
    late: usize,
}

impl Summary {
    fn new(times: &mut [Duration], budget: Duration) -> Self {
        let (worst_block, &worst) = times.iter().enumerate().max_by_key(|(_, t)| *t).unwrap();
        let late = times.iter().filter(|&&d| d > budget).count();
        let mean = times.iter().sum::<Duration>().as_secs_f64() / times.len() as f64;
        times.sort_unstable();
        Self {
            mean,
            p99: times[(times.len() * 99).div_ceil(100) - 1],
            worst,
            worst_block,
            late,
        }
    }
}

fn record(
    csv: &mut String,
    host: &str,
    session: &Session,
    window: Window,
    repeats: usize,
) -> Result<()> {
    let mut reference: Option<Vec<[f32; 2]>> = None;
    let Window {
        rate,
        frames,
        blocks,
        warmup,
    } = window;
    let name = session.name;
    let budget = window.budget();
    for pass in 1..=repeats {
        let (mut engine, prep) = session.prepare(rate)?;
        let mut run = window
            .play(&mut engine)
            .with_context(|| format!("{name} pass {pass}"))?;
        drop(engine);
        let t = Summary::new(&mut run.timings, budget);
        let peak = run.signal.peak_db();
        if let Some(first) = &reference {
            ensure!(
                identical(first, &run.audio),
                "{name} diverged on pass {pass}"
            );
        } else {
            reference = Some(run.audio);
        }
        let (fader, view) = session.editor(rate)?;
        let ms = |d: Duration| d.as_secs_f64() * 1e3;
        let us = |d: Duration| d.as_secs_f64() * 1e6;
        write!(
            csv,
            "{host},{name},{pass},{repeats},{},{rate},{frames},{warmup},{blocks}",
            session.start
        )?;
        write!(
            csv,
            ",{},{},{:.6},{:.6},{:.6},{:.6}",
            prep.score_bytes,
            prep.engine_bytes,
            ms(prep.compile),
            ms(prep.init),
            ms(fader),
            ms(view)
        )?;
        writeln!(
            csv,
            ",{:.4},{:.4},{:.4},{:.4},{},{},{:.4},{:.4},{peak:.4}",
            us(budget),
            t.mean * 1e6,
            us(t.p99),
            us(t.worst),
            t.worst_block,
            t.late,
            t.mean * 100. / budget.as_secs_f64(),
            t.p99.div_duration_f64(budget) * 100.
        )?;
    }
    Ok(())
}

pub(super) fn measure() -> Result<()> {
    ensure!(
        !cfg!(debug_assertions) && !cfg!(feature = "audio") && !cfg!(feature = "midi"),
        "Use cargo capacity"
    );
    ensure!(
        env::var_os("CADENCE_CAPACITY_STEP").is_none()
            || env::var_os("CADENCE_CAPACITY_PROJECT").is_some(),
        "CADENCE_CAPACITY_STEP requires CADENCE_CAPACITY_PROJECT"
    );
    let host = metadata();
    let mut csv = format!("{HEADER}\n");
    let standard = Window::new(48000, 128, 6);
    let mut sessions = vec![committed_song()?];
    if let Some(file) = env::var_os("CADENCE_CAPACITY_PROJECT") {
        let step = env::var("CADENCE_CAPACITY_STEP")
            .unwrap_or_else(|_| "0".into())
            .parse::<u64>()?;
        sessions.push(fixtures::song("local", &Path::new(ROOT).join(file), step)?);
    }
    for (name, parts) in [
        ("one", Parts::dry(1, 1)),
        ("idle4", Parts::dry(4, 1)),
        ("idle8", Parts::dry(8, 1)),
        ("idle16", Parts::dry(16, 1)),
        ("four", Parts::dry(4, 4)),
        ("eight", Parts::dry(8, 8)),
        ("sixteen", Parts::dry(16, 16)),
        ("shared16", Parts::dry(1, 16)),
        ("lanes32", Parts::dry(16, 32)),
        ("routed16", Parts::routed(16)),
    ] {
        record(&mut csv, &host, &parts.session(name), standard, 5)?;
    }
    sessions.push(Parts::routed(32).session("routed32"));
    for session in sessions {
        record(&mut csv, &host, &session, standard, 5)?;
        for (rate, frames) in [(48000, 64), (48000, 512), (96000, 128)] {
            record(&mut csv, &host, &session, Window::new(rate, frames, 4), 3)?;
        }
    }
    for (name, tones, gate) in [
        ("chord64", 2, 3.5),
        ("chord96", 3, 3.5),
        ("chord128", 4, 3.5),
        ("chord192", 6, 3.5),
        ("short128", 4, 1.5),
    ] {
        let case = Parts::chord(tones, gate).session(name);
        record(&mut csv, &host, &case, Window::new(48000, 128, 3), 3)?;
    }
    let path = Path::new(ROOT).join("target/capacity.csv");
    write_atomic_bytes(&path, 1024 * 1024, csv.as_bytes())?;
    println!(
        "Wrote {} observations to {}",
        csv.lines().count() - 1,
        path.display()
    );
    Ok(())
}

#[test]
fn smoke_report_exercises_the_committed_song_without_a_device() -> Result<()> {
    let mut csv = String::new();
    let host = "rev,clean,version,profile,compiler,os,arch,cores,host";
    record(
        &mut csv,
        host,
        &committed_song()?,
        Window {
            warmup: 1,
            blocks: 128,
            ..Window::new(48000, 128, 1)
        },
        2,
    )?;
    assert_eq!(csv.lines().count(), 2);
    for line in csv.lines() {
        assert_eq!(line.split(',').count(), HEADER.split(',').count());
    }
    Ok(())
}

#[test]
fn csv_metadata_cannot_change_the_number_of_records() {
    assert_eq!(
        field("chip, \"fast\"\nsecond"),
        "\"chip, \"\"fast\"\" second\""
    );
}

#[test]
fn percentile_and_deadlines_include_the_slowest_block() {
    let mut times = vec![Duration::from_micros(10); 100];
    times[2] = Duration::from_micros(30);
    times[8] = Duration::from_micros(20);
    let t = Summary::new(&mut times, Duration::from_micros(20));
    assert_eq!(t.worst_block, 2);
    assert_eq!(t.p99, Duration::from_micros(20));
    assert_eq!(t.late, 1);
}
