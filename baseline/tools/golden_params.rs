//! Writes what every parameter does at the reference commit: its facts, and the result of
//! each conversion, text form, parse, nudge and check at fixed inputs.
//!
//! Run inside a checkout of the reference commit, as an integration test of `cadence-core`:
//! copy this file to `crates/core/tests/golden_params.rs`, then
//! `GOLDEN_OUT=<file> cargo test -p cadence-core --test golden_params`.
//! One line per result: family, parameter, operation, input, output, separated by tabs.

use cadence_core::filter_patterns::FilterGrooveCatalog;
use cadence_core::material::Project;
use cadence_core::mixer::{EffectParam, OutParam, RackRef};
use cadence_core::params::{ConductorSlotParam, NodeParam, ParamRef, VoiceSlotParam};
use cadence_core::rack::{
    cable_amount_range, cable_default_amount, cable_units_hint, denormalize_cable_amount,
    format_cable_amount, format_compact_cable_amount, normalize_cable_amount, nudge_cable_amount,
    parse_cable_amount, InPort, ModuleKindTag, ModuleParam, RackParam, ZoneParam,
};
use std::fmt::Write as _;

const NORMS: [f32; 10] = [0.0, 0.1, 0.25, 0.5, 0.75, 0.9, 1.0, -0.5, 1.5, f32::NAN];
const FRAMES: [f32; 8] = [0.0, 1.0, 12_000.0, 24_000.0, 48_000.0, 96_000.0, -1.0, f32::NAN];
const TEXTS: [&str; 64] = [
    "0", "1", "0.5", "50%", "-50%", "100%", "200%", "-6db", "+3 dB", "0db", "1200hz", "1.8khz",
    "440", "25ms", "0.4s", "2s", "c3", "F#4", "Bb2", "60", "l50", "R20", "c", "center", "on",
    "off", "true", "false", "+7", "-12", "12st", "-5 st", "7ct", "90°", "+2 oct", "1/16", "1/4",
    "3/16", "end", "sine", "saw", "square", "lp", "hp", "bp", "poly", "mono", "white", "pink",
    "", "abc", "nan", "inf", "1e3", "  0.25  ", "12 bit", "4:1", "2.5:1", "120", "120bpm", "x2",
    "1/2", "16", "-1",
];

type Text<'a> = Box<dyn Fn(f32) -> String + 'a>;

struct Ops<'a> {
    family: String,
    name: &'static str,
    facts: Vec<(&'static str, String)>,
    range: (f32, f32),
    default: Option<f32>,
    normalize: Text<'a>,
    denormalize: Text<'a>,
    format: Text<'a>,
    compact: Text<'a>,
    format_normalized: Text<'a>,
    parse: Box<dyn Fn(&str) -> String + 'a>,
    parse_value: Option<Box<dyn Fn(&str) -> String + 'a>>,
    nudge: Box<dyn Fn(f32, i8, bool) -> String + 'a>,
    validate: Text<'a>,
}

fn num(v: f32) -> String {
    format!("{v:?}")
}

fn opt(v: Option<f32>) -> String {
    v.map_or_else(|| "None".to_string(), num)
}

fn res(v: anyhow::Result<f32>) -> String {
    match v {
        Ok(v) => num(v),
        Err(e) => format!("ERR {e:#}"),
    }
}

fn check(v: anyhow::Result<()>) -> String {
    match v {
        Ok(()) => "ok".to_string(),
        Err(e) => format!("ERR {e:#}"),
    }
}

fn natives(range: (f32, f32), default: Option<f32>) -> Vec<f32> {
    let (lo, hi) = range;
    if hi > 1.0e30 {
        return FRAMES.to_vec();
    }
    let mut out = vec![
        lo,
        hi,
        (lo + hi) / 2.0,
        lo + (hi - lo) * 0.25,
        lo - 1.0,
        hi + 1.0,
        0.0,
        1.0,
        f32::NAN,
    ];
    out.extend(default);
    let mut seen: Vec<u32> = Vec::new();
    out.retain(|v| {
        let bits = v.to_bits();
        !seen.contains(&bits) && {
            seen.push(bits);
            true
        }
    });
    out
}

fn dump(out: &mut String, p: &Ops<'_>) {
    let mut line = |op: &str, input: &str, output: &str| {
        let clean = output.replace('\t', " ").replace('\n', " ");
        writeln!(out, "{}\t{}\t{op}\t{input}\t{clean}", p.family, p.name).unwrap();
    };
    for (fact, value) in &p.facts {
        line("fact", fact, value);
    }
    line("fact", "range", &format!("{:?}..={:?}", p.range.0, p.range.1));
    line("fact", "default", &opt(p.default));
    let natives = natives(p.range, p.default);
    let in_range: Vec<f32> = natives
        .iter()
        .copied()
        .filter(|v| v.is_finite() && *v >= p.range.0 && *v <= p.range.1)
        .collect();
    for &v in &natives {
        line("normalize", &num(v), &(p.normalize)(v));
        line("format", &num(v), &(p.format)(v));
        line("compact", &num(v), &(p.compact)(v));
        line("validate", &num(v), &(p.validate)(v));
    }
    for &n in &NORMS {
        line("denormalize", &num(n), &(p.denormalize)(n));
        line("format_normalized", &num(n), &(p.format_normalized)(n));
    }
    let mut texts: Vec<String> = TEXTS.iter().map(|t| t.to_string()).collect();
    for &v in &in_range {
        for text in [(p.format)(v), (p.compact)(v)] {
            if !texts.contains(&text) {
                texts.push(text);
            }
        }
    }
    for text in &texts {
        line("parse", &format!("{text:?}"), &(p.parse)(text));
        if let Some(parse_value) = &p.parse_value {
            line("parse_value", &format!("{text:?}"), &parse_value(text));
        }
    }
    for &v in &in_range {
        for dir in [-1i8, 1] {
            for coarse in [false, true] {
                let input = format!("{} {dir:+} {}", num(v), if coarse { "coarse" } else { "fine" });
                line("nudge", &input, &(p.nudge)(v, dir, coarse));
            }
        }
    }
}

#[test]
fn write_golden_parameter_table() {
    let grooves = FilterGrooveCatalog::default();
    let mut out = String::new();

    for p in RackParam::ALL {
        dump(
            &mut out,
            &Ops {
                family: "rack".into(),
                name: p.name(),
                facts: vec![
                    ("label", p.label().into()),
                    ("module", p.module().into()),
                    ("policy", format!("{:?}", p.policy())),
                    ("automatable", p.is_automatable().to_string()),
                    ("hint", p.units_hint().into()),
                ],
                range: p.range(),
                default: Some(p.default_native()),
                normalize: Box::new(move |v| num(p.normalize(v))),
                denormalize: Box::new(move |n| num(p.denormalize(n))),
                format: Box::new(move |v| p.format_native(v)),
                compact: Box::new(move |v| p.format_compact_dial(v)),
                format_normalized: Box::new(move |n| p.format_normalized(n)),
                parse: Box::new(move |t| res(p.parse_value_native(t))),
                parse_value: None,
                nudge: Box::new(move |v, d, c| num(p.nudge_native(v, d, c))),
                validate: Box::new(move |v| check(p.validate_native(v))),
            },
        );
    }

    for p in ZoneParam::ALL {
        dump(
            &mut out,
            &Ops {
                family: "zone".into(),
                name: p.name(),
                facts: vec![
                    ("label", p.label().into()),
                    ("policy", format!("{:?}", p.policy())),
                    ("automatable", p.is_automatable().to_string()),
                    ("discrete", p.is_discrete().to_string()),
                    ("hint", p.units_hint().into()),
                ],
                range: p.range(),
                default: Some(p.default_native()),
                normalize: Box::new(move |v| num(p.normalize(v))),
                denormalize: Box::new(move |n| num(p.denormalize(n))),
                format: Box::new(move |v| p.format_native(v)),
                compact: Box::new(move |v| p.format_compact_dial(v)),
                format_normalized: Box::new(move |n| p.format_normalized(n)),
                parse: Box::new(move |t| res(p.parse_value_native(t))),
                parse_value: None,
                nudge: Box::new(move |v, d, c| num(p.nudge_native(v, d, c))),
                validate: Box::new(move |v| check(p.validate_native(v))),
            },
        );
    }

    for p in ModuleParam::ALL {
        let frame_counts: &[usize] = if p.is_frame_based() { &[0, 48_000] } else { &[0] };
        for &frames in frame_counts {
            dump(
                &mut out,
                &Ops {
                    family: if p.is_frame_based() {
                        format!("module@{frames}")
                    } else {
                        "module".into()
                    },
                    name: p.name(),
                    facts: vec![
                        ("label", p.label().into()),
                        ("policy", format!("{:?}", p.policy())),
                        ("unit", format!("{:?}", p.unit())),
                        ("automatable", p.is_automatable().to_string()),
                        ("discrete", p.is_discrete().to_string()),
                        ("frame_based", p.is_frame_based().to_string()),
                        ("logarithmic", p.is_logarithmic().to_string()),
                        ("division", p.is_division().to_string()),
                        ("hint", p.units_hint().into()),
                    ],
                    range: p.range(),
                    default: None,
                    normalize: Box::new(move |v| opt(p.normalize_with_frames(v, frames))),
                    denormalize: Box::new(move |n| opt(p.denormalize_with_frames(n, frames))),
                    format: Box::new(move |v| p.format_native(v, frames)),
                    compact: Box::new(move |v| p.format_compact_dial(v, frames)),
                    format_normalized: Box::new(move |n| p.format_normalized(n, frames)),
                    parse: Box::new(move |t| res(p.parse_value_native(t))),
                    parse_value: Some(Box::new(move |t| res(p.parse_value(t, frames)))),
                    nudge: Box::new(move |v, d, c| num(p.nudge_native(v, d, c))),
                    validate: Box::new(move |v| check(p.validate_native(v))),
                },
            );
        }
    }

    for p in EffectParam::ALL {
        let grooves = &grooves;
        dump(
            &mut out,
            &Ops {
                family: "effect".into(),
                name: p.name(),
                facts: vec![
                    ("label", p.label().into()),
                    ("unit", format!("{:?}", p.unit())),
                    ("discrete", p.is_discrete().to_string()),
                    ("logarithmic", p.is_logarithmic().to_string()),
                    ("hint", p.units_hint().into()),
                ],
                range: p.range(),
                default: None,
                normalize: Box::new(move |v| num(p.normalize(v))),
                denormalize: Box::new(move |n| num(p.denormalize(n))),
                format: Box::new(move |v| p.format_native(v, grooves)),
                compact: Box::new(move |v| p.format_compact_dial_with(v, grooves)),
                format_normalized: Box::new(move |n| p.format_normalized(n, grooves)),
                parse: Box::new(move |t| res(p.parse_value_native(t, grooves))),
                parse_value: Some(Box::new(move |t| res(p.parse_value(t, grooves)))),
                nudge: Box::new(move |v, d, c| num(p.nudge_native(v, d, c, grooves))),
                validate: Box::new(move |v| check(p.validate_native(v))),
            },
        );
    }

    macro_rules! score_family {
        ($family:literal, $ty:ty) => {
            for p in <$ty>::ALL {
                let p = *p;
                dump(
                    &mut out,
                    &Ops {
                        family: $family.into(),
                        name: p.slug(),
                        facts: vec![
                            ("label", p.label().into()),
                            ("integer", p.is_integer().to_string()),
                            ("hint", p.units_hint().into()),
                        ],
                        range: p.bounds(),
                        default: Some(p.default_native()),
                        normalize: Box::new(move |v| num(p.normalize(v))),
                        denormalize: Box::new(move |n| num(p.denormalize(n))),
                        format: Box::new(move |v| p.format_native(v)),
                        compact: Box::new(move |v| p.format_compact_dial(v)),
                        format_normalized: Box::new(move |n| p.format_normalized(n)),
                        parse: Box::new(move |t| res(p.parse_native(t))),
                        parse_value: None,
                        nudge: Box::new(move |v, d, c| num(p.nudge_native(v, d, c))),
                        validate: Box::new(move |v| check(p.validate_native(v))),
                    },
                );
            }
        };
    }
    score_family!("node", NodeParam);
    score_family!("voice_slot", VoiceSlotParam);
    score_family!("conductor_slot", ConductorSlotParam);

    // A cable's amount is defined by the input it feeds. Only a control input
    // depends on the kind of module it belongs to.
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
        let name: &'static str = if port == InPort::Cv {
            Box::leak(format!("{}.{}", kind.slug(), port.slug()).into_boxed_str())
        } else {
            port.slug()
        };
        dump(
            &mut out,
            &Ops {
                family: "cable".into(),
                name,
                facts: vec![("hint", cable_units_hint(kind, port).into())],
                range: cable_amount_range(kind, port),
                default: Some(cable_default_amount(kind, port)),
                normalize: Box::new(move |v| num(normalize_cable_amount(kind, port, v))),
                denormalize: Box::new(move |n| num(denormalize_cable_amount(kind, port, n))),
                format: Box::new(move |v| format_cable_amount(kind, port, v)),
                compact: Box::new(move |v| format_compact_cable_amount(kind, port, v)),
                format_normalized: Box::new(move |n| {
                    format_cable_amount(kind, port, denormalize_cable_amount(kind, port, n))
                }),
                parse: Box::new(move |t| res(parse_cable_amount(kind, port, t))),
                parse_value: None,
                nudge: Box::new(move |v, d, c| num(nudge_cable_amount(kind, port, v, d, c))),
                validate: Box::new(move |_| "n/a".into()),
            },
        );
    }

    // Addresses whose parameter is defined where the address is resolved.
    let project = Project::default();
    let master = RackRef::Master;
    let addressed: [(&'static str, ParamRef); 5] = [
        (
            "out.gain",
            ParamRef::Out {
                rack: master,
                param: OutParam::Gain,
            },
        ),
        (
            "out.pan",
            ParamRef::Out {
                rack: master,
                param: OutParam::Pan,
            },
        ),
        (
            "send",
            ParamRef::Send {
                rack: RackRef::Rack(1),
                target: 2,
            },
        ),
        ("macro", ParamRef::Macro { index: 0 }),
        (
            "mod_link",
            ParamRef::RackModLink {
                rack: master,
                link: 0,
            },
        ),
    ];
    for (name, address) in addressed {
        let spec = project.param_spec_or_fallback(address);
        let grooves = &grooves;
        dump(
            &mut out,
            &Ops {
                family: "address".into(),
                name,
                facts: vec![
                    ("taper", format!("{:?}", spec.taper)),
                    ("automatable", spec.caps.automatable.to_string()),
                    ("discrete", spec.caps.discrete.to_string()),
                    ("bipolar", spec.caps.bipolar.to_string()),
                    ("clearable", spec.caps.clearable.to_string()),
                    ("multiplicative_mod", spec.caps.multiplicative_mod.to_string()),
                    ("hint", spec.units_hint.into()),
                ],
                range: spec.bounds(),
                default: Some(spec.default_native),
                normalize: Box::new(move |v| opt(spec.normalize(v, 0))),
                denormalize: Box::new(move |n| opt(spec.denormalize(n, 0))),
                format: Box::new(move |v| spec.format(v, 0, grooves)),
                compact: Box::new(move |v| spec.format_compact_dial(v, 0, grooves)),
                format_normalized: Box::new(move |n| spec.format_normalized(n, 0, grooves)),
                parse: Box::new(move |t| res(spec.parse(t, grooves))),
                parse_value: None,
                nudge: Box::new(move |v, d, c| num(spec.nudge_native(v, d, c, 0, grooves))),
                validate: Box::new(move |v| check(spec.validate_native(v))),
            },
        );
    }

    match std::env::var_os("GOLDEN_OUT") {
        Some(path) => std::fs::write(path, out).unwrap(),
        None => print!("{out}"),
    }
}
