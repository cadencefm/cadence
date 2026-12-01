//! Unit tests for `SafeTag`, `ParamSpec` / `ValueScale` SPOT math, `NodeBody` parameter tables,
//! and 4-domain port coercions.

mod topology_and_io;
mod wire_param_and_invariants;

use super::*;
use crate::dsp::gain::{CHANNEL_GAIN_UNITY_NORM, MAX_CHANNEL_GAIN};

pub(super) fn all_sample_node_bodies() -> Vec<NodeBody> {
    vec![
        NodeBody::Section(SectionSpec::default()),
        NodeBody::Notes(NotesSpec::default()),
        NodeBody::Euclidean(EuclidSpec::default()),
        NodeBody::Curve(CurveSpec::default()),
        NodeBody::Macro(MacroSpec::default()),
        NodeBody::Transform(TransformOp::Transpose {
            amount: 0,
            mode: TransposeMode::Semitones,
        }),
        NodeBody::Transform(TransformOp::Fold {
            low_midi: 48,
            high_midi: 72,
        }),
        NodeBody::Transform(TransformOp::Arp {
            mode: ArpMode::Up,
            rate_div: 1,
            octaves: 1,
            gate: 0.75,
        }),
        NodeBody::Transform(TransformOp::Follow { voice_lead: false }),
        NodeBody::Transform(TransformOp::Velocity { scale: 1.0 }),
        NodeBody::Transform(TransformOp::TimeScale { num: 1, den: 1 }),
        NodeBody::Transform(TransformOp::Swing { amount: 0.0 }),
        NodeBody::Transform(TransformOp::Rotate { steps: 0 }),
        NodeBody::Transform(TransformOp::Reverse),
        NodeBody::Transform(TransformOp::Ratchet {
            count: 2,
            decay: 0.0,
        }),
        NodeBody::Transform(TransformOp::Degrade { prob: 1.0, seed: 0 }),
        NodeBody::Transform(TransformOp::Every {
            period: 4,
            cycle_hit: 4,
            op: Box::new(TransformOp::Reverse),
        }),
        NodeBody::Transform(TransformOp::Mask),
        NodeBody::Transform(TransformOp::Shape),
        NodeBody::Transform(TransformOp::Concat),
        NodeBody::Transform(TransformOp::Stack),
        NodeBody::Vco(Default::default()),
        NodeBody::Sampler(Default::default()),
        NodeBody::Noise(Default::default()),
        NodeBody::AudioIn(Default::default()),
        NodeBody::Env(Default::default()),
        NodeBody::Lfo(Default::default()),
        NodeBody::Filter(Default::default()),
        NodeBody::Drive(Default::default()),
        NodeBody::LoFi(Default::default()),
        NodeBody::Resonator(Default::default()),
        NodeBody::Vca(Default::default()),
        NodeBody::Eq(Default::default()),
        NodeBody::Compressor(Default::default()),
        NodeBody::Limiter(Default::default()),
        NodeBody::Chorus(Default::default()),
        NodeBody::Delay(Default::default()),
        NodeBody::Reverb(Default::default()),
        NodeBody::Bus(BusSpec::group()),
        NodeBody::Bus(BusSpec::aux_return()),
        NodeBody::Bus(BusSpec::master()),
    ]
}

#[test]
fn safe_tag_excludes_hjkl_and_allocator_prefers_mnemonics_with_fallback() {
    assert_eq!(SafeTag::ALL.len(), 22);
    for (idx, &tag) in SafeTag::ALL.iter().enumerate() {
        assert_eq!(tag.index(), idx);
        let ch = tag.as_char();
        assert!(ch.is_ascii_lowercase());
        assert!(!matches!(ch, 'h' | 'j' | 'k' | 'l'));
        assert_eq!(SafeTag::from_char(ch), Some(tag));
        assert_eq!(SafeTag::from_char(tag.as_upper_char()), Some(tag));
        let lower_json = format!("\"{ch}\"");
        let upper_json = format!("\"{}\"", tag.as_upper_char());
        assert_eq!(serde_json::to_string(&tag).unwrap(), lower_json);
        assert_eq!(serde_json::from_str::<SafeTag>(&lower_json).unwrap(), tag);
        assert_eq!(serde_json::from_str::<SafeTag>(&upper_json).unwrap(), tag);
    }
    for forbidden in ['h', 'j', 'k', 'l', 'H', 'J', 'K', 'L', '0', '-', ' '] {
        assert_eq!(SafeTag::from_char(forbidden), None);
        assert!(serde_json::from_str::<SafeTag>(&format!("\"{forbidden}\"")).is_err());
    }

    let mut alloc = SafeTagAllocator::new();
    assert_eq!(alloc.allocate("Cutoff"), Some(SafeTag::C));
    // 'h', 'j', 'k', 'l' in labels must be skipped cleanly in favor of valid letters.
    assert_eq!(alloc.allocate("Hold"), Some(SafeTag::O));
    assert_eq!(alloc.allocate("Jump"), Some(SafeTag::U));
    assert_eq!(alloc.allocate("Key"), Some(SafeTag::E));
    assert_eq!(alloc.allocate("Level"), Some(SafeTag::V));
    // Duplicate label falls back to next free mnemonic character, then canonical order.
    assert_eq!(alloc.allocate("Cutoff"), Some(SafeTag::T));
    assert_eq!(alloc.allocate("123"), Some(SafeTag::A));

    while alloc.remaining() > 0 {
        assert!(alloc.allocate("???").is_some());
    }
    assert_eq!(alloc.used_count(), 22);
    assert_eq!(alloc.allocate("Extra"), None);
}

#[test]
fn every_node_body_and_wire_has_unique_safe_tags_and_roundtrips_params() {
    let bodies = all_sample_node_bodies();
    assert_eq!(bodies.len(), 41);

    for mut body in bodies {
        assert!(
            body.validate().is_ok(),
            "{} failed default validate",
            body.kind_label()
        );
        let specs = body.param_specs();
        let mut seen_tags = SafeTagAllocator::new();
        for (idx, spec) in specs.iter().enumerate() {
            assert_eq!(
                spec.id,
                ParamId(idx as u16),
                "{} param_specs must have contiguous ParamId(0..N)",
                body.kind_label()
            );
            assert!(
                seen_tags.reserve(spec.tag),
                "{} has duplicate SafeTag {:?} on '{}'",
                body.kind_label(),
                spec.tag,
                spec.name
            );
            let default_read = body.read_param_norm(spec.id).unwrap();
            assert!(
                (default_read - spec.default_norm).abs() < 1e-3,
                "{}.{} default_norm={} != read_param_norm={}",
                body.kind_label(),
                spec.name,
                spec.default_norm,
                default_read
            );
        }

        // Sweep normalized writes across 0.0, 0.5, 1.0, and restore default_norm.
        for spec in specs {
            for &target_norm in &[0.0_f32, 0.5, 1.0, spec.default_norm] {
                assert!(body.write_param_norm(spec.id, target_norm));
                let read_back = body.read_param_norm(spec.id).unwrap();
                assert!((0.0..=1.0).contains(&read_back));
            }
        }
        assert!(
            body.validate().is_ok(),
            "{} failed validate after normalized parameter sweep",
            body.kind_label()
        );
        assert!(!body.write_param_norm(ParamId(999), 0.5));
        assert!(body.read_param_norm(ParamId(999)).is_none());
    }

    let mut wire_tags = SafeTagAllocator::new();
    for (idx, spec) in wire_param_specs().iter().enumerate() {
        assert_eq!(spec.id, ParamId(idx as u16));
        assert!(wire_tags.reserve(spec.tag));
    }
}

#[test]
fn value_scale_composes_dsp_math_nudges_formats_and_parses_cleanly() {
    // 1. DbFader console taper: 0 -> -inf, 0.75 -> +0.0 dB, 1.0 -> +6.0 dB.
    let fader = ValueScale::DbFader;
    assert_eq!(fader.denormalize(0.0), 0.0);
    assert!((fader.denormalize(CHANNEL_GAIN_UNITY_NORM) - 1.0).abs() < 1e-6);
    assert!((fader.denormalize(1.0) - MAX_CHANNEL_GAIN).abs() < 1e-6);
    assert_eq!(fader.format(0.0), "-inf dB");
    assert_eq!(fader.format(CHANNEL_GAIN_UNITY_NORM), "+0.0 dB");
    assert_eq!(fader.format(1.0), "+6.0 dB");
    assert_eq!(fader.parse("-inf").unwrap(), 0.0);
    assert!((fader.parse("0 dB").unwrap() - CHANNEL_GAIN_UNITY_NORM).abs() < 1e-6);
    assert!((fader.parse("200%").unwrap() - 1.0).abs() < 1e-6);
    assert!(fader.parse("+7 dB").is_err());
    let stepped_up = fader.nudge(0.0, 1, false);
    assert!(stepped_up > 0.0);
    assert_eq!(fader.nudge(stepped_up, -1, false), 0.0);

    // 2. LogHz frequency taper.
    let hz = ValueScale::LogHz {
        min_hz: 20.0,
        max_hz: 20_000.0,
    };
    let n440 = hz.parse("440 Hz").unwrap();
    assert!((hz.denormalize(n440) - 440.0).abs() < 0.05);
    assert_eq!(hz.format(n440), "440 Hz");
    let n2k = hz.parse("2.0 kHz").unwrap();
    assert_eq!(hz.format(n2k), "2.00 kHz");
    assert!(hz.nudge(n440, 1, false) > n440);
    assert!(hz.parse("10 Hz").is_err());

    // 3. Semitones, DbLinear, Linear, Percent, Choice, Bool format <-> parse roundtrips.
    let semi = ValueScale::Semitones { min: -24, max: 24 };
    assert_eq!(semi.format(0.5), "0 st");
    let up_oct = semi.nudge(0.5, 1, true);
    assert_eq!(semi.format(up_oct), "+12 st");
    assert!((semi.parse("+12 st").unwrap() - up_oct).abs() < 1e-6);

    let db_lin = ValueScale::DbLinear {
        min_db: -12.0,
        max_db: 12.0,
        step_db: 0.5,
    };
    let minus_3 = db_lin.parse("-3.0 dB").unwrap();
    assert_eq!(db_lin.format(minus_3), "-3.0 dB");

    let bip = ValueScale::Percent { bipolar: true };
    assert_eq!(bip.parse("Center").unwrap(), 0.5);
    assert!((bip.parse("L50").unwrap() - 0.25).abs() < 1e-6);
    assert!((bip.parse("R100%").unwrap() - 1.0).abs() < 1e-6);
    assert_eq!(bip.format(0.25), "-50%");
    assert!((bip.parse(&bip.format(0.25)).unwrap() - 0.25).abs() < 1e-6);

    let choice = ValueScale::Choice(&["Sine", "Triangle", "Saw", "Pulse"]);
    let saw = choice.parse("saw").unwrap();
    assert_eq!(choice.format(saw), "Saw");
    assert_eq!(choice.format(choice.nudge(saw, 1, false)), "Pulse");

    let b = ValueScale::Bool;
    assert_eq!(b.parse("on").unwrap(), 1.0);
    assert_eq!(b.parse("false").unwrap(), 0.0);
    assert_eq!(b.format(1.0), "On");
}

#[test]
fn port_coercions_enforce_four_domains_and_cross_port_synthesis() {
    let sec = NodeBody::Section(SectionSpec::default());
    let notes = NodeBody::Notes(NotesSpec::default());
    let euclid = NodeBody::Euclidean(EuclidSpec::default());
    let curve = NodeBody::Curve(CurveSpec::default());
    let mac = NodeBody::Macro(MacroSpec::default());
    let follow = NodeBody::Transform(TransformOp::Follow { voice_lead: true });
    let mask = NodeBody::Transform(TransformOp::Mask);
    let reverse = NodeBody::Transform(TransformOp::Reverse);
    let vco = NodeBody::Vco(Default::default());
    let res = NodeBody::Resonator(Default::default());
    let vca = NodeBody::Vca(Default::default());
    let master = NodeBody::Bus(BusSpec::master());
    let group_bus = NodeBody::Bus(BusSpec::group());

    // Score transitions vs generator activations.
    assert_eq!(
        coerce_port(&sec, OutPort::Out, &sec, InPort::ScoreIn),
        Some(PortCoercion::Identity(SignalKind::Score))
    );
    assert!(can_connect(
        &sec,
        OutPort::Activate,
        &notes,
        InPort::ScoreActivate
    ));
    assert!(!can_connect(
        &sec,
        OutPort::Out,
        &notes,
        InPort::ScoreActivate
    ));
    assert!(!can_connect(&sec, OutPort::Activate, &sec, InPort::ScoreIn));

    // Cross-port synthesis: Notes -> Resonator.PitchCv + Euclidean -> Resonator.TrigIn.
    assert_eq!(
        coerce_port(&notes, OutPort::Out, &res, InPort::PitchCv),
        Some(PortCoercion::EventsToPitchCv)
    );
    assert_eq!(
        coerce_port(&euclid, OutPort::Out, &res, InPort::TrigIn),
        Some(PortCoercion::EventsToTrigGate)
    );
    assert_eq!(
        coerce_port(&euclid, OutPort::Out, &master, InPort::SidechainTrig),
        Some(PortCoercion::EventsToSidechain)
    );

    // Transform SideIn domain specificity: Follow expects Control; Mask expects Events; Reverse is unary.
    assert!(can_connect(&curve, OutPort::Out, &follow, InPort::SideIn));
    assert!(!can_connect(&notes, OutPort::Out, &follow, InPort::SideIn));
    assert!(can_connect(&euclid, OutPort::Out, &mask, InPort::SideIn));
    assert!(!can_connect(&curve, OutPort::Out, &mask, InPort::SideIn));
    assert!(!accepts_in_port(&reverse, InPort::SideIn));
    assert!(accepts_in_port(&vco, InPort::FmIn));
    assert!(!accepts_in_port(&vco, InPort::ScoreIn));

    // Control modulatable vs Structural Param(ParamId) check.
    assert!(can_connect(
        &mac,
        OutPort::Out,
        &vco,
        InPort::Param(ParamId(1))
    )); // Tune = Continuous
    assert!(!can_connect(
        &mac,
        OutPort::Out,
        &notes,
        InPort::Param(ParamId(0))
    )); // Length = Structural

    // Audio-rate modulation & Master sink restriction.
    assert_eq!(
        coerce_port(&vco, OutPort::Out, &vco, InPort::FmIn),
        Some(PortCoercion::AudioToModulation)
    );
    assert_eq!(
        coerce_port(&vco, OutPort::Out, &vca, InPort::Cv),
        Some(PortCoercion::AudioToModulation)
    );
    assert!(can_connect(
        &group_bus,
        OutPort::Out,
        &master,
        InPort::AudioIn
    ));
    assert!(!can_connect(
        &master,
        OutPort::Out,
        &group_bus,
        InPort::AudioIn
    ));
}
