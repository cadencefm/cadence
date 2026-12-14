//! Answers every question in the golden parameter table with the rebuilt
//! crates, one line for each line of the table and in the same order, so the
//! two files compare line by line.
//!
//! `cargo run --manifest-path baseline/tools/params_now/Cargo.toml -- <golden.tsv> > <now.tsv>`
//!
//! With `--table` in place of the path it prints every parameter's
//! specification as a table for review.
//!
//! A line reads `PENDING` where the rebuilt crates do not hold that family
//! yet, `GONE` where they no longer keep that fact, and `NO SAMPLE` where the
//! table asks about a sampler's marker with no sample to measure it against.

use cadence_id::{id, LinkId, ModulatorId, RackId};
use cadence_model::arrangement::context::{ConductorParam, VoiceParam};
use cadence_model::macros::Macro;
use cadence_model::material::transform::NodeParam;
use cadence_notation::name;
use cadence_notation::spec::{Direction, Scale, Snap, Spec, Step, Stride};
use cadence_sound::filter_grooves::GrooveBank;
use cadence_sound::instrument::{
    cable_amount_spec, InPort, Instrument, ModuleKindTag, ModuleParam, RackParam, SampleMarker,
    SamplerParams, UpdatePolicy, ZoneParam,
};
use cadence_sound::mixer::{
    DuckParam, EffectParam, Mixer, MixerParam, ModKindTag, ModLink, ModTarget, Modulator, Rack,
    RackSend, Strip, StripParam, StripRef,
};
use std::io::Write as _;

/// What the rebuilt crates know about one parameter of the table.
struct Now<'a> {
    spec: Spec<'a>,
    label: Option<&'static str>,
    policy: Option<UpdatePolicy>,
    /// Whether where it rests is the parameter's own, and not its kind's.
    rests: bool,
    checks: bool,
}

fn num(v: f32) -> String {
    format!("{v:?}")
}

fn unquote(debug: &str) -> String {
    let inner = &debug[1..debug.len() - 1];
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('0') => out.push('\0'),
            Some('u') => {
                let hex: String = chars.by_ref().skip(1).take_while(|c| *c != '}').collect();
                out.push(char::from_u32(u32::from_str_radix(&hex, 16).unwrap()).unwrap());
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

fn answer(now: &Now<'_>, op: &str, input: &str) -> String {
    let spec = &now.spec;
    let value = || input.parse::<f32>().unwrap();
    let read = |text: &str| spec.read(text);
    match op {
        "fact" => match input {
            "label" => now.label.map_or("GONE".into(), str::to_string),
            "policy" => now.policy.map_or("GONE".into(), |p| format!("{p:?}")),
            "automatable" => now
                .policy
                .map_or("GONE".into(), |p| p.is_automatable().to_string()),
            "discrete" => spec.is_discrete().to_string(),
            "integer" => matches!(spec.scale(), Scale::Whole).to_string(),
            "logarithmic" => matches!(spec.scale(), Scale::Logarithmic).to_string(),
            "bipolar" => spec.is_bipolar().to_string(),
            "hint" => spec.hint().to_string(),
            "range" => format!("{:?}..={:?}", spec.span().low, spec.span().high),
            "default" if now.rests => num(spec.default()),
            "default" => "None".into(),
            _ => "GONE".into(),
        },
        "normalize" => num(spec.normalize(value())),
        "denormalize" => num(spec.denormalize(value())),
        "format" => spec.write(value()),
        "compact" => spec.write_short(value()),
        "format_normalized" => spec.write(spec.denormalize(value())),
        "validate" if !now.checks => "n/a".into(),
        "validate" => match spec.check(value()) {
            Ok(()) => "ok".into(),
            Err(refusal) => format!("ERR {refusal:?}"),
        },
        "parse" => match read(&unquote(input)) {
            Ok(v) => num(v),
            Err(refusal) => format!("ERR {refusal:?}"),
        },
        "parse_value" => match read(&unquote(input)) {
            Ok(v) => num(spec.normalize(v)),
            Err(refusal) => format!("ERR {refusal:?}"),
        },
        "nudge" => {
            let mut parts = input.split(' ');
            let from: f32 = parts.next().unwrap().parse().unwrap();
            let direction = match parts.next().unwrap() {
                "+1" => Direction::Up,
                _ => Direction::Down,
            };
            let stride = match parts.next().unwrap() {
                "coarse" => Stride::Coarse,
                _ => Stride::Fine,
            };
            num(spec.nudge(from, direction, stride))
        }
        other => panic!("the table asks {other:?}, which this tool does not answer"),
    }
}

fn cable(name: &str) -> Spec<'static> {
    match name.split_once('.') {
        Some((kind, port)) => cable_amount_spec(
            ModuleKindTag::parse(kind).unwrap(),
            InPort::parse(port).unwrap(),
        ),
        None => cable_amount_spec(ModuleKindTag::Vco, InPort::parse(name).unwrap()),
    }
}

fn step(spec: &Spec<'_>) -> String {
    match spec.step() {
        Step::Quanta {
            per_unit,
            fine,
            coarse,
        } => format!(
            "{} / {}, on a grid of {}",
            fine / per_unit,
            coarse / per_unit,
            1.0 / per_unit
        ),
        Step::Grid { fine, coarse } => format!("{fine} / {coarse}, each on its own grid"),
        Step::Add { fine, coarse } => format!("{fine} / {coarse}, added"),
        Step::Fraction { fine, coarse } => format!("{fine} / {coarse} of the range"),
        Step::Ratio { fine, coarse, snap } => format!(
            "×{fine} / ×{coarse}{}",
            match snap {
                Snap::None => "",
                Snap::Whole => ", to a whole number",
                Snap::TenthsBelowTen => ", to a tenth below ten and a whole number above",
            }
        ),
        Step::Decibels { fine, coarse } => format!("{fine} dB / {coarse} dB"),
        Step::Along { fine, coarse, .. } => format!("{fine} / {coarse} places along its order"),
    }
}

fn scale(spec: &Spec<'_>) -> &'static str {
    match spec.scale() {
        Scale::Linear => "linear",
        Scale::Logarithmic => "logarithmic",
        Scale::Whole => "whole",
        Scale::Listed(_) => "listed",
        Scale::Fader => "fader",
    }
}

/// The two racks of the mixer the address lines are asked of.
const LEAD: RackId = id!(RackId(1));
const VERB: RackId = id!(RackId(2));

/// Every parameter's specification, one row each.
fn table() {
    let grooves = GrooveBank::empty();
    let mut rows: Vec<(&str, String, Spec<'_>)> = Vec::new();
    for p in RackParam::ALL {
        rows.push(("rack", p.slug().into(), p.spec()));
    }
    for p in ZoneParam::ALL {
        rows.push(("zone", p.slug().into(), p.spec()));
    }
    for &kind in ModuleKindTag::ALL {
        for &p in kind.params() {
            let name = format!("{}.{}", kind.slug(), p.slug());
            rows.push(("module", name, kind.spec(p).unwrap()));
        }
    }
    for &kind in cadence_sound::mixer::EffectKindTag::ALL {
        for &p in kind.params() {
            let name = format!("{}.{}", kind.slug(), p.slug());
            rows.push(("effect", name, kind.spec(p, &grooves).unwrap()));
        }
    }
    let mut inputs: Vec<(ModuleKindTag, InPort)> = [
        InPort::In,
        InPort::PitchCv,
        InPort::FmIn,
        InPort::PwCv,
        InPort::TrigIn,
    ]
    .into_iter()
    .map(|port| (ModuleKindTag::Vco, port))
    .collect();
    inputs.extend(ModuleKindTag::ALL.iter().map(|&kind| (kind, InPort::Cv)));
    for (kind, port) in inputs {
        let name = if port == InPort::Cv {
            format!("{}.{}", kind.slug(), port.slug())
        } else {
            port.slug().to_string()
        };
        rows.push(("cable", name, cable_amount_spec(kind, port)));
    }
    for &p in StripParam::ALL {
        rows.push(("out", p.slug().into(), p.spec()));
    }
    rows.push(("send", "level".into(), RackSend::LEVEL));
    rows.push(("mod link", "depth".into(), ModLink::DEPTH));
    for &p in DuckParam::ALL {
        rows.push(("duck", p.slug().into(), p.spec()));
    }

    println!("| Family | Parameter | Range | Rests at | Scale | Nudge: fine / coarse | Typed as |");
    println!("|---|---|---|---|---|---|---|");
    for (family, name, spec) in rows {
        let span = spec.span();
        println!(
            "| {family} | `{name}` | {} to {} | {} | {} | {} | {} |",
            spec.write(span.low),
            spec.write(span.high),
            spec.write(spec.default()),
            scale(&spec),
            step(&spec),
            spec.hint(),
        );
    }
}

fn main() {
    let golden = std::env::args()
        .nth(1)
        .expect("the golden table's path, or --table");
    if golden == "--table" {
        return table();
    }
    let golden = std::fs::read_to_string(golden).unwrap();
    let grooves = GrooveBank::empty();
    let mixer = {
        let lead = Rack::playing(LEAD, name!("Lead"), Instrument::demo_bass()).expect("a rack");
        let verb = Rack::empty(VERB, name!("Verb"));
        let mut mixer =
            Mixer::new(Strip::master(), vec![lead, verb], Vec::new()).expect("a whole mixer");
        let lead = StripRef::Rack(LEAD);
        let wobble = Modulator::of(ModulatorId::FIRST, name!("Wobble"), ModKindTag::Lfo);
        mixer.add_modulator(lead, wobble).expect("room for it");
        let pan = ModTarget::Strip {
            param: StripParam::Pan,
        };
        let link = ModLink::new(LinkId::FIRST, ModulatorId::FIRST, pan, 0.0).expect("a link");
        mixer.add_link(lead, link).expect("room for it");
        mixer
    };
    let sampler = SamplerParams::default();
    let markers: Vec<_> = SampleMarker::ALL
        .iter()
        .map(|&m| (m, sampler.marker(m, 48_000).unwrap()))
        .collect();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();

    for line in golden.lines() {
        let mut fields = line.splitn(5, '\t');
        let (family, name, op, input) = (
            fields.next().unwrap(),
            fields.next().unwrap(),
            fields.next().unwrap(),
            fields.next().unwrap(),
        );
        let plain = |spec| Now {
            spec,
            label: None,
            policy: None,
            rests: true,
            checks: true,
        };
        let now = match family {
            "rack" => RackParam::parse(name).map(|p| Now {
                label: Some(p.label()),
                policy: Some(p.policy()),
                ..plain(p.spec())
            }),
            "zone" => ZoneParam::parse(name).map(|p| Now {
                label: Some(p.label()),
                policy: Some(p.policy()),
                ..plain(p.spec())
            }),
            "module" => ModuleParam::parse(name).map(|p| Now {
                label: Some(p.label()),
                policy: Some(p.policy()),
                rests: false,
                ..plain(p.spec())
            }),
            "module@48000" => SampleMarker::parse(name).map(|m| {
                let marker = &markers.iter().find(|(at, _)| *at == m).unwrap().1;
                Now {
                    label: Some(m.label()),
                    policy: Some(m.policy()),
                    rests: false,
                    ..plain(marker.spec())
                }
            }),
            "effect" => EffectParam::parse(name).map(|p| Now {
                label: Some(p.label()),
                rests: false,
                ..plain(if p == EffectParam::EnvPattern {
                    grooves.pattern_spec()
                } else {
                    p.spec()
                })
            }),
            "cable" => Some(Now {
                checks: false,
                ..plain(cable(name))
            }),
            "node" => NodeParam::parse(name).map(|p| Now {
                label: Some(p.label()),
                ..plain(p.spec())
            }),
            "voice_slot" => VoiceParam::parse(name).map(|p| Now {
                label: Some(p.label()),
                ..plain(p.spec())
            }),
            "conductor_slot" => ConductorParam::parse(name).map(|p| Now {
                label: Some(p.label()),
                ..plain(p.spec())
            }),
            "address" => {
                let lead = StripRef::Rack(LEAD);
                let param = match name {
                    "out.gain" => Some(MixerParam::Strip {
                        strip: lead,
                        param: StripParam::Gain,
                    }),
                    "out.pan" => Some(MixerParam::Strip {
                        strip: lead,
                        param: StripParam::Pan,
                    }),
                    "send" => Some(MixerParam::Send {
                        rack: LEAD,
                        target: VERB,
                    }),
                    "mod_link" => Some(MixerParam::ModLink {
                        strip: lead,
                        link: LinkId::FIRST,
                    }),
                    _ => None,
                };
                match name {
                    "macro" => Some(plain(Macro::VALUE)),
                    _ => param
                        .and_then(|param| mixer.spec(param, &grooves))
                        .map(plain),
                }
            }
            _ => None,
        };
        let output = match &now {
            Some(now) => answer(now, op, input).replace('\t', " ").replace('\n', " "),
            None if family == "module@0" => "NO SAMPLE".into(),
            None => "PENDING".into(),
        };
        writeln!(out, "{family}\t{name}\t{op}\t{input}\t{output}").unwrap();
    }
}
