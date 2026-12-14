//! Writes what every committed project and take compiles to at the reference commit: the
//! events a score holds, with the tempo, the parameter lanes, the mixer automation and the
//! record of where each event came from.
//!
//! Run inside a checkout of the reference commit, as an integration test of `cadence-formats`:
//! copy this file to `crates/formats/tests/golden_scores.rs`, then
//! `GOLDEN_OUT=<directory> cargo test -p cadence-formats --test golden_scores`.
//! One file per project or take. One fact per line, separated by tabs: the window it belongs
//! to, the kind of fact, then its fields. Racks are named by identity and parameters by name,
//! so the lines say nothing of how a score is laid out in memory.

use cadence_core::filter_patterns::CompiledFilterPattern;
use cadence_core::material::{LiveFlags, LiveSegment, Project, LIVE_RING_BARS, LIVE_RING_STEPS};
use cadence_core::mixer::{CompiledMixerTarget, MixerParamTarget, OutParam, RackRef};
use cadence_core::params::InstrumentParam;
use cadence_core::score::{FrameValue, ModLane, ScoreWindow};
use cadence_core::timeline::Segment;
use cadence_formats::filter_grooves::load_filter_grooves_file;
use cadence_formats::project::load_document;
use cadence_formats::take::load_take;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const PROJECTS: [&str; 12] = [
    "examples/demo",
    "examples/drum-machines",
    "examples/fivefold-live",
    "examples/glass-cathedral",
    "examples/iron-circuit",
    "examples/material-lab",
    "examples/meridian",
    "examples/midnight-pulse",
    "examples/shared-ground",
    "factory-sources/edm-kit",
    "factory-sources/tr-808",
    "factory-sources/tr-909",
];
const TAKES: [&str; 2] = [
    "examples/fivefold-live/takes/set.take.jsonl",
    "examples/meridian/takes/lead.take.jsonl",
];
/// What the host renders a take with unless told otherwise.
const TAKE_TAIL_BARS: u32 = 2;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn rack_ref(rack: RackRef) -> String {
    match rack {
        RackRef::Master => "master".into(),
        RackRef::Rack(id) => id.to_string(),
    }
}

fn instrument(target: InstrumentParam) -> String {
    match target {
        InstrumentParam::Rack { param } => format!("rack.{}", param.name()),
        InstrumentParam::Zone { zone, param } => format!("zone{zone}.{}", param.name()),
        InstrumentParam::Module {
            zone,
            module,
            param,
        } => format!("zone{zone}.module{module}.{}", param.name()),
        InstrumentParam::Cable { zone, cable } => format!("zone{zone}.cable{cable}"),
    }
}

fn mixer(target: CompiledMixerTarget) -> String {
    match target {
        CompiledMixerTarget::Param(MixerParamTarget::Out { rack, param }) => {
            let param = match param {
                OutParam::Gain => "gain",
                OutParam::Pan => "pan",
            };
            format!("out.{}.{param}", rack_ref(rack))
        }
        CompiledMixerTarget::Param(MixerParamTarget::Send { rack, target }) => {
            format!("send.{}.{target}", rack_ref(rack))
        }
        CompiledMixerTarget::Param(MixerParamTarget::Device { device_id, param }) => {
            format!("effect.{device_id}.{}", param.name())
        }
        CompiledMixerTarget::Param(MixerParamTarget::RackMod {
            rack,
            modulator,
            param,
        }) => format!("mod.{}.{modulator}.{}", rack_ref(rack), param.name()),
        CompiledMixerTarget::Param(MixerParamTarget::RackModLink { rack, link }) => {
            format!("link.{}.{link}", rack_ref(rack))
        }
        CompiledMixerTarget::OutGainScale { rack } => format!("out.{}.gain_scale", rack_ref(rack)),
    }
}

/// Runs of the same value as `value*count`, so a held lane is one entry.
fn runs<T: PartialEq>(values: &[T], show: impl Fn(&T) -> String) -> String {
    let mut out = String::new();
    let mut at = 0;
    while at < values.len() {
        let run = values[at..]
            .iter()
            .take_while(|v| show(v) == show(&values[at]))
            .count();
        if !out.is_empty() {
            out.push(' ');
        }
        match run {
            1 => out.push_str(&show(&values[at])),
            _ => write!(out, "{}*{run}", show(&values[at])).unwrap(),
        }
        at += run;
    }
    out
}

/// Points as `step=value`, with a value held over consecutive steps as `first..last=value`.
fn held(points: &[(u32, String)]) -> String {
    let mut out = String::new();
    let mut at = 0;
    while at < points.len() {
        let (first, value) = &points[at];
        let run = points[at..]
            .iter()
            .zip(*first..)
            .take_while(|((step, held), expected)| step == expected && held == value)
            .count();
        if !out.is_empty() {
            out.push(' ');
        }
        match run {
            1 => write!(out, "{first}={value}").unwrap(),
            _ => write!(out, "{first}..{}={value}", first + run as u32 - 1).unwrap(),
        }
        at += run;
    }
    out
}

fn or_dash(text: String) -> String {
    if text.is_empty() {
        "-".into()
    } else {
        text
    }
}

fn lanes<T: PartialEq>(
    out: &mut String,
    window: &str,
    kind: &str,
    score: &ScoreWindow,
    lanes: &[ModLane<T>],
    show: impl Fn(&T) -> String + Copy,
) {
    let mut lines: Vec<String> = lanes
        .iter()
        .map(|lane| {
            format!(
                "{window}\t{kind}\t{}\t{}\t{:?}\t{}",
                score.racks[lane.rack_idx as usize].rack.id,
                instrument(lane.target),
                lane.mode,
                runs(&lane.values, show),
            )
        })
        .collect();
    lines.sort();
    for line in lines {
        writeln!(out, "{line}").unwrap();
    }
}

fn pattern(out: &mut String, window: &str, effect: u64, pattern: &CompiledFilterPattern) {
    let steps: Vec<String> = pattern.steps[..pattern.length as usize]
        .iter()
        .map(u8::to_string)
        .collect();
    writeln!(
        out,
        "{window}\ttrigger\t{effect}\t{}\t{}\t{}\t{}",
        pattern.resolution,
        pattern.length,
        pattern.smooth_attack,
        steps.join(" "),
    )
    .unwrap();
}

fn window(out: &mut String, window: &str, score: &ScoreWindow) {
    let rack = |idx: u8| score.racks[idx as usize].rack.id;
    let mut head = |name: &str, value: String| {
        writeln!(out, "{window}\thead\t{name}\t{value}").unwrap();
    };
    head("title", score.title.clone());
    head("bpm", format!("{:?}", score.bpm));
    head("meter", format!("{}", score.time_signature));
    head("root", score.root_midi.to_string());
    head("scale", format!("{:?}", score.scale));
    head("bars", score.bars.to_string());
    head("end", format!("{:?}", score.end_rule));
    head(
        "live",
        match score.live_window {
            Some(live) => format!("{}..{} stop {:?}", live.start, live.end, live.stop_at),
            None => "-".into(),
        },
    );
    head("steps", score.step_ranges.len().to_string());
    head("sounding", format!("{:?}", score.required_rack_ids));

    let mut tempo: Option<f64> = None;
    for (step, bpm) in score.step_bpm.iter().enumerate() {
        if tempo != Some(*bpm) {
            writeln!(out, "{window}\ttempo\t{step}\t{bpm:?}").unwrap();
            tempo = Some(*bpm);
        }
    }

    for (step, &(start, end)) in score.step_ranges.iter().enumerate() {
        // Events are stored in the order the racks are laid out. Racks are put in the order
        // of their identities here, and what one rack plays keeps the order it was given.
        let mut events: Vec<_> = score.events[start as usize..end as usize].iter().collect();
        events.sort_by(|a, b| {
            a.offset
                .total_cmp(&b.offset)
                .then(rack(a.rack_idx).cmp(&rack(b.rack_idx)))
        });
        for event in events {
            let chord: Vec<String> = event.chord[..event.chord_len as usize]
                .iter()
                .map(|tone| format!("{}:{:?}:{:?}", tone.midi, tone.velocity, tone.gate))
                .collect();
            let locks = &score.locks
                [event.lock_start as usize..event.lock_start as usize + event.lock_len as usize];
            let locks: Vec<String> = locks
                .iter()
                .map(|lock| format!("{}={:?}", instrument(lock.target), lock.value))
                .collect();
            writeln!(
                out,
                "{window}\tevent\t{step}\t{:?}\t{}\t{}\t{}\t{:?}\t{:?}\t{}\t{}",
                event.offset,
                rack(event.rack_idx),
                event
                    .lane_id
                    .map_or_else(|| "-".into(), |lane| lane.to_string()),
                event.midi,
                event.velocity,
                event.gate,
                or_dash(chord.join(" ")),
                or_dash(locks.join(" ")),
            )
            .unwrap();
        }
    }

    lanes(out, window, "lane", score, &score.mod_lanes, |v| {
        format!("{v:?}")
    });
    lanes(
        out,
        window,
        "frames",
        score,
        &score.frame_lanes,
        |v| match v {
            FrameValue::Written => "written".into(),
            FrameValue::Native(frame) => frame.to_string(),
            FrameValue::Normalized(position) => format!("~{position:?}"),
        },
    );

    let mut automations: Vec<String> = score
        .mixer
        .automations
        .iter()
        .map(|automation| {
            let points: Vec<(u32, String)> = automation
                .points
                .iter()
                .map(|point| (point.step, format!("{:?}", point.value)))
                .collect();
            format!(
                "{window}\tautomation\t{}\t{:?}\t{}",
                mixer(automation.target),
                automation.mode,
                held(&points),
            )
        })
        .collect();
    automations.sort();
    for line in automations {
        writeln!(out, "{line}").unwrap();
    }
    for (effect, compiled) in &score.mixer.filter_env_triggers {
        pattern(out, window, *effect, compiled);
    }

    // Readers find origins by song step. Their order within a step is put beyond doubt here.
    let mut origins: Vec<_> = score
        .provenance
        .iter()
        .map(|origin| {
            (
                origin.song_step,
                origin.rack,
                origin.lane,
                origin.placement,
                origin.node,
                origin.pattern_time,
                origin.local_exception,
            )
        })
        .collect();
    origins.sort_unstable();
    for (step, rack, lane, placement, node, time, exception) in origins {
        writeln!(
            out,
            "{window}\torigin\t{step}\t{rack}\t{lane}\t{placement}\t{node}\t{time}\t{exception}"
        )
        .unwrap();
    }
}

fn write(name: &str, out: &str) {
    let name = name.replace('/', "-");
    match std::env::var_os("GOLDEN_OUT") {
        Some(dir) => std::fs::write(Path::new(&dir).join(format!("{name}.tsv")), out).unwrap(),
        None => print!("{out}"),
    }
}

/// The arrangement as live playback hears it: one segment from the first step, nothing
/// launched over it.
fn live(
    project: &Project,
    flags: &LiveFlags,
    base: u64,
    grooves: &Arc<[CompiledFilterPattern]>,
) -> ScoreWindow {
    let segments = [LiveSegment {
        from: 0,
        song: project,
        flags,
        active: &[],
        timeline: Some(Segment::new(0, 0, None, project.end)),
        audition: None,
        live_values: &[],
    }];
    project
        .compile_live_window_with_grooves(
            flags,
            base,
            LIVE_RING_BARS,
            &segments,
            None,
            Arc::clone(grooves),
        )
        .unwrap()
}

#[test]
fn golden_scores() {
    let root = root();
    let grooves = load_filter_grooves_file(&root.join("presets/filter_grooves.json"))
        .unwrap()
        .compiled_bank();

    let loaded = PROJECTS.map(|name| {
        let (project, flags) = load_document(&root.join(name).join("project.json")).unwrap();
        (name, project, flags)
    });
    // The song a session starts with when it is given none is built in, not a file.
    let built_in = ("built-in-sketch", Project::demo(), LiveFlags::default());
    for (name, project, flags) in loaded.into_iter().chain([built_in]) {
        let mut out = String::new();
        let song = project
            .compile_with_grooves(&flags, &[], Arc::clone(&grooves))
            .unwrap();
        window(&mut out, "song", &song);
        for base in [0, LIVE_RING_STEPS] {
            window(
                &mut out,
                &format!("live@{base}"),
                &live(&project, &flags, base, &grooves),
            );
        }
        write(name, &out);
    }

    for name in TAKES {
        let take = load_take(&root.join(name)).unwrap();
        let mut out = String::new();
        for (start, score) in take
            .compile_with_grooves(TAKE_TAIL_BARS, Arc::clone(&grooves))
            .unwrap()
        {
            window(&mut out, &format!("take@{start}"), &score);
        }
        write(name.trim_end_matches(".take.jsonl"), &out);
    }
}
