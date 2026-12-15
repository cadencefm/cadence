//! Writes what songs compile to with the rebuilt crates, one fact a line, in the form
//! of the golden score tables under `baseline/reference/scores/`, so the two compare
//! line by line once sorted.
//!
//! `cargo run --manifest-path baseline/tools/scores_now/Cargo.toml -- <directory>`
//!
//! One file per song. A line is the window it belongs to, the kind of fact, then its
//! fields, separated by tabs. Racks are named by identity and parameters by name.
//!
//! The songs are the one a session starts with and the committed projects, which are
//! read by [`old_project`], and the committed takes, read by [`old_take`]. Beside each project's table goes `<name>.left-out.txt`:
//! what its file holds that the project made of it does not.

mod live;

use scores_now::{old_project, old_take};

use cadence_dsp::env::CompiledFilterPattern;
use cadence_eval::played::Played;
use cadence_eval::song::Uncompiled;
use cadence_eval::walk::Walk;
use cadence_model::project::Project;
use cadence_playback::score::{Score, Span};
use cadence_playback::sound::{MixerTarget, Sound};
use cadence_sound::control::{Control, InstrumentParam, MarkerRef};
use cadence_sound::filter_grooves::GrooveBank;
use cadence_sound::instrument::FrameValue;
use cadence_sound::mixer::{LiveFlags, MixerParam, StripRef};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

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
    "examples/fivefold-live/takes/set",
    "examples/meridian/takes/lead",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn strip(strip: StripRef) -> String {
    match strip {
        StripRef::Master => "master".into(),
        StripRef::Rack(id) => id.to_string(),
    }
}

fn instrument(param: InstrumentParam) -> String {
    match param {
        InstrumentParam::Rack { param } => format!("rack.{}", param.slug()),
        InstrumentParam::Zone { zone, param } => format!("zone{zone}.{}", param.slug()),
        InstrumentParam::Module {
            zone,
            module,
            param,
        } => format!("zone{zone}.module{module}.{}", param.slug()),
        InstrumentParam::Cable { zone, cable } => format!("zone{zone}.cable{cable}"),
    }
}

fn marker(at: MarkerRef) -> String {
    let MarkerRef {
        zone,
        module,
        marker,
    } = at;
    format!("zone{zone}.module{module}.{}", marker.slug())
}

fn control(control: Control) -> String {
    match control {
        Control::Param(param) => instrument(param),
        Control::Marker(at) => marker(at),
    }
}

fn mixed(target: MixerTarget) -> String {
    match target {
        MixerTarget::GainScale(at) => format!("out.{}.gain_scale", strip(at)),
        MixerTarget::Param(MixerParam::Strip { strip: at, param }) => {
            format!("out.{}.{}", strip(at), param.slug())
        }
        MixerTarget::Param(MixerParam::Send { rack, target }) => format!("send.{rack}.{target}"),
        MixerTarget::Param(MixerParam::Effect { device, param }) => {
            format!("effect.{device}.{}", param.slug())
        }
        MixerTarget::Param(MixerParam::Modulator {
            strip: at,
            modulator,
            param,
        }) => format!("mod.{}.{modulator}.{}", strip(at), param.slug()),
        MixerTarget::Param(MixerParam::ModLink { strip: at, link }) => {
            format!("link.{}.{link}", strip(at))
        }
    }
}

/// Runs of the same value as `value*count`, so a held lane is one entry.
fn runs<T>(values: &[T], show: impl Fn(&T) -> String) -> String {
    let shown: Vec<String> = values.iter().map(show).collect();
    let mut out: Vec<String> = Vec::new();
    let mut at = 0;
    while at < shown.len() {
        let run = shown[at..].iter().take_while(|v| **v == shown[at]).count();
        out.push(match run {
            1 => shown[at].clone(),
            _ => format!("{}*{run}", shown[at]),
        });
        at += run;
    }
    out.join(" ")
}

/// A value a step as `step=value`, with a value held over consecutive steps as
/// `first..last=value`.
fn held(values: &[f32]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut at = 0;
    while at < values.len() {
        let value = format!("{:?}", values[at]);
        let same = |held: &&f32| format!("{held:?}") == value;
        let run = values[at..].iter().take_while(same).count();
        out.push(match run {
            1 => format!("{at}={value}"),
            _ => format!("{at}..{}={value}", at + run - 1),
        });
        at += run;
    }
    out.join(" ")
}

fn or_dash(text: String) -> String {
    if text.is_empty() {
        "-".into()
    } else {
        text
    }
}

fn pattern(out: &mut String, window: &str, effect: String, pattern: &CompiledFilterPattern) {
    let steps = &pattern.steps[..usize::from(pattern.length)];
    let steps: Vec<String> = steps.iter().map(u8::to_string).collect();
    let CompiledFilterPattern {
        resolution,
        length,
        smooth_attack,
        ..
    } = pattern;
    let steps = steps.join(" ");
    writeln!(
        out,
        "{window}\ttrigger\t{effect}\t{resolution}\t{length}\t{smooth_attack}\t{steps}"
    )
    .unwrap();
}

fn sound(out: &mut String, window: &str, sound: &Sound) {
    let rack = |slot| sound.rack(slot).map(|rack| rack.id().to_string());
    let rack = |slot| rack(slot).unwrap_or_else(|| "?".into());
    let mut lines: Vec<String> = Vec::new();
    for lane in sound.params() {
        let (at, moving) = (lane.at, &lane.moving);
        let values = runs(moving.values(), |v| format!("{v:?}"));
        let name = instrument(at.control);
        let mode = moving.mode();
        lines.push(format!(
            "{window}\tlane\t{}\t{name}\t{mode:?}\t{values}",
            rack(at.rack)
        ));
    }
    lines.sort();
    let mut frames: Vec<String> = Vec::new();
    for lane in sound.marker_lanes() {
        let (at, moving) = (lane.at, &lane.moving);
        let values = runs(moving.values(), |v| match v {
            FrameValue::Written => "written".into(),
            FrameValue::Native(frame) => frame.to_string(),
            FrameValue::Normalized(position) => format!("~{position:?}"),
        });
        let name = marker(at.control);
        let mode = moving.mode();
        frames.push(format!(
            "{window}\tframes\t{}\t{name}\t{mode:?}\t{values}",
            rack(at.rack)
        ));
    }
    frames.sort();
    let mut automations: Vec<String> = Vec::new();
    for lane in sound.mixed() {
        let (name, mode) = (mixed(lane.at), lane.moving.mode());
        let values = held(lane.moving.values());
        automations.push(format!("{window}\tautomation\t{name}\t{mode:?}\t{values}"));
    }
    automations.sort();
    for line in lines.into_iter().chain(frames).chain(automations) {
        writeln!(out, "{line}").unwrap();
    }
    for (effect, compiled) in sound.triggers() {
        pattern(out, window, effect.to_string(), compiled);
    }
}

fn score(out: &mut String, window: &str, score: &Score) {
    let mut head = |name: &str, value: String| {
        writeln!(out, "{window}\thead\t{name}\t{value}").unwrap();
    };
    head("bpm", format!("{:?}", score.tempo().base().as_f64()));
    let (end, live) = match score.span() {
        Span::Song { end } => (format!("{end:?}"), "-".to_string()),
        Span::Live { from, stop_at } => {
            let until = from + score.steps() as u64;
            ("-".into(), format!("{from}..{until} stop {stop_at:?}"))
        }
    };
    head("end", end);
    head("live", live);
    head("steps", score.steps().to_string());
    let sounding: Vec<String> = score.sounding().iter().map(|id| id.to_string()).collect();
    head("sounding", format!("[{}]", sounding.join(", ")));
    // A score at one tempo throughout says so in its head alone.
    let mut tempo: Option<f64> = None;
    let stepped = !score.tempo().is_steady();
    for slot in (0..score.steps()).filter(|_| stepped) {
        let bpm = score.tempo().at(slot).as_f64();
        if tempo != Some(bpm) {
            writeln!(out, "{window}\ttempo\t{slot}\t{bpm:?}").unwrap();
            tempo = Some(bpm);
        }
    }
    let rack = |slot| score.sound().rack(slot).map(|rack| rack.id());
    for slot in 0..score.steps() {
        // Events are held in the order the racks are laid out. Racks are put in the
        // order of their identities here, and what one rack plays keeps its order.
        let mut events: Vec<_> = score.events_in(slot).iter().collect();
        events.sort_by(|a, b| {
            let starts = a.offset().get().total_cmp(&b.offset().get());
            starts.then(rack(a.rack()).cmp(&rack(b.rack())))
        });
        for event in events {
            let tones = event.tones();
            let lead = tones.lead();
            let chord = tones.iter().skip(1).map(|tone| {
                let (velocity, gate) = (tone.velocity.as_f32(), tone.gate.as_f32());
                format!("{}:{velocity:?}:{gate:?}", tone.pitch.get())
            });
            let chord: Vec<String> = chord.collect();
            let locks = score.locks(event).iter().map(|lock| {
                let position = lock.position();
                format!("{}={position:?}", control(lock.control()))
            });
            let locks: Vec<String> = locks.collect();
            let on = rack(event.rack()).map_or("?".into(), |id| id.to_string());
            let lane = event.lane().map_or("-".into(), |lane| lane.to_string());
            writeln!(
                out,
                "{window}\tevent\t{slot}\t{:?}\t{on}\t{lane}\t{}\t{:?}\t{:?}\t{}\t{}",
                event.offset().get(),
                lead.pitch.get(),
                lead.velocity.as_f32(),
                lead.gate.as_f32(),
                or_dash(chord.join(" ")),
                or_dash(locks.join(" ")),
            )
            .unwrap();
        }
    }
    sound(out, window, score.sound());
}

/// Where each note of the song came from: the song step, the rack, the lane, the item,
/// the item's node, the step of the node it was read at, and whether it is one of the
/// item's own notes.
fn origins(
    out: &mut String,
    window: &str,
    walk: &mut Walk<'_>,
    flags: &LiveFlags,
) -> Result<(), Uncompiled> {
    let mut origins = Vec::new();
    walk.sung(flags, |spot, played: Played| {
        let (lane, song_step) = (spot.lane, spot.song_step);
        let item = spot.shown.laid.item();
        let node = item.play().map(|play| play.node.get());
        let from = (lane.rack.get(), lane.id.get(), item.id().get());
        let read = (node.unwrap_or(0), played.node_step, played.exception);
        origins.push((song_step, from, read));
        Ok::<(), Uncompiled>(())
    })?;
    origins.sort_unstable();
    for (step, (rack, lane, item), (node, time, own)) in origins {
        writeln!(
            out,
            "{window}\torigin\t{step}\t{rack}\t{lane}\t{item}\t{node}\t{time}\t{own}"
        )
        .unwrap();
    }
    Ok(())
}

fn song(project: &Project, flags: &LiveFlags, grooves: &GrooveBank) -> Result<String, Uncompiled> {
    let mut out = String::new();
    let mut walk = Walk::new(project.parts(), grooves);
    let compiled = walk.song(flags)?;
    score(&mut out, "song", &compiled);
    origins(&mut out, "song", &mut walk, compiled.sound().flags())?;
    live::windows(&mut out, project, flags, grooves)?;
    Ok(out)
}

/// How much of each kind of thing a project holds, to set beside what its file holds.
fn census(project: &Project) -> String {
    let (mixer, arrangement) = (project.mixer(), project.arrangement());
    let instruments = || mixer.racks().iter().filter_map(|rack| rack.instrument());
    let zones = || instruments().flat_map(|instrument| instrument.zones());
    let modules: usize = zones().map(|(_, zone)| zone.graph().modules().len()).sum();
    let cables: usize = zones().map(|(_, zone)| zone.graph().cables().len()).sum();
    let pins: usize = instruments().map(|held| held.panel_pins().len()).sum();
    let effects: usize = mixer.strips().map(|(_, strip)| strip.chain().len()).sum();
    let sends: usize = mixer.racks().iter().map(|rack| rack.sends().len()).sum();
    let routed = mixer
        .racks()
        .iter()
        .filter(|rack| !rack.output().is_master());
    let launches: usize = arrangement
        .lanes()
        .iter()
        .map(|lane| lane.launch.len())
        .sum();
    let bound: usize = project
        .macros()
        .iter()
        .map(|(_, held)| held.bindings().len())
        .sum();
    let held = arrangement
        .settings()
        .map(|(_, set)| set.pins.iter().count());
    let counts = [
        ("nodes", project.nodes().len()),
        ("racks", mixer.racks().len()),
        ("instruments", instruments().count()),
        ("zones", zones().count()),
        ("modules", modules),
        ("cables", cables),
        ("panel pins", pins),
        ("effects", effects),
        ("sends", sends),
        ("outputs to a rack", routed.count()),
        ("ducks", mixer.ducks().len()),
        ("lanes", arrangement.lanes().len()),
        ("launches", launches),
        ("sections", arrangement.sections().len()),
        ("instances", arrangement.instances().len()),
        ("items", arrangement.items().count()),
        ("modulations", project.modulations().len()),
        ("macros", project.macros().iter().count()),
        ("bindings", bound),
        ("section pins", held.sum()),
    ];
    let counts: Vec<String> = counts.iter().map(|(of, n)| format!("{n} {of}")).collect();
    counts.join(", ")
}

fn main() {
    let dir = std::env::args().nth(1).expect("a directory to write to");
    let write = |name: String, out: String| {
        std::fs::write(Path::new(&dir).join(name), out).expect("the file is written");
    };
    let root = root();
    let grooves = old_project::grooves(&root.join("presets/filter_grooves.json"));
    let grooves = grooves.expect("the groove bank reads");

    let sketch = song(&Project::sketch(), &LiveFlags::default(), &grooves);
    write(
        "built-in-sketch.tsv".into(),
        sketch.expect("the sketch compiles"),
    );

    for name in PROJECTS {
        let table = name.replace('/', "-");
        let read = match old_project::read(&root.join(name).join("project.json")) {
            Ok(read) => read,
            Err(why) => {
                eprintln!("{name}: not read: {why}");
                continue;
            }
        };
        let left_out: String = read
            .left_out
            .iter()
            .map(|line| format!("{line}\n"))
            .collect();
        write(format!("{table}.left-out.txt"), left_out);
        eprintln!("{name}: read, {} left out", read.left_out.len());
        eprintln!("{name}: holds {}", census(&read.project));
        match song(&read.project, &read.flags, &grooves) {
            Ok(out) => write(format!("{table}.tsv"), out),
            Err(why) => eprintln!("{name}: not compiled: {why:?}"),
        }
    }
    for name in TAKES {
        let table = name.replace('/', "-");
        let take = match old_take::read(&root.join(format!("{name}.take.jsonl"))) {
            Ok(take) => take,
            Err(why) => {
                eprintln!("{name}: not read: {why}");
                continue;
            }
        };
        let left_out: String = take
            .left_out
            .iter()
            .map(|line| format!("{line}\n"))
            .collect();
        write(format!("{table}.left-out.txt"), left_out);
        let changes = take.states.len() - 1;
        eprintln!(
            "{name}: read, {} left out, heard anew at {changes} steps",
            take.left_out.len()
        );
        let mut out = String::new();
        match live::take(&mut out, &take, &grooves) {
            Ok(()) => write(format!("{table}.tsv"), out),
            Err(why) => eprintln!("{name}: not compiled: {why:?}"),
        }
    }
}
