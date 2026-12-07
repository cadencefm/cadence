//! Four signal port domains ([`SignalKind`]), typed endpoints ([`OutPort`], [`InPort`]),
//! and static boundary coercion rules ([`can_connect`], [`coerce_port`]).

use crate::graph::ids::{ParamId, WireId};
use crate::graph::nodes::{BusRole, NodeBody, TransformOp};
use crate::graph::wires::{event_wire_param_specs, wire_param_specs};
use serde::{Deserialize, Serialize};

/// Signal domain carried across a [`crate::graph::SmartWire`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalKind {
    /// Section roadmap transitions and root-generator activations.
    Score,
    /// Discrete musical note, chord, and trigger events in rational beat time.
    Events,
    /// Continuous scalar modulation (`[0, 1]` or `[-1, 1]`) and harmonic degree streams.
    Control,
    /// Stereo audio sample streams and audio-rate FM / ring-mod signals.
    Audio,
}

/// Source output endpoint on a [`crate::graph::Node`].
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum OutPort {
    /// Primary domain output of the node (`Score`, `Events`, `Control`, or `Audio`).
    #[default]
    Out,
    /// Section-scoped generator activation output (`Section.Activate -> Node.ScoreActivate`).
    Activate,
}

/// Destination input endpoint on a [`crate::graph::Node`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InPort {
    /// Any modulatable `ParamSpec` (`policy != Structural`) on the target node.
    Param(ParamId),
    /// Any modulatable `ParamSpec` on an existing [`crate::graph::SmartWire`] terminating at
    /// this destination node (`wire.to.0 == target_wire.to.0`).
    WireParam { wire: WireId, param: ParamId },
    /// Stereo audio input on processors and buses (multiple wires sum linearly).
    AudioIn,
    /// Unified 1-wire `Events` input (`Split` demux input, and voice-chain heads `Vco`, `Sampler`,
    /// `Env`, `Resonator`, `Noise` distributing Pitch + Gate/Trig across the voice chain).
    Events,
    /// `1V/Oct` / semitone pitch input (`Vco`, `Sampler`, `Resonator`).
    PitchCv,
    /// Gate / strike onset input (`Env`, `Sampler`, `Resonator`).
    TrigIn,
    /// Explicit cross-node voice choke trigger input (`Env`, `Sampler`, `Resonator`).
    Choke,
    /// Audio-rate through-zero linear FM input (`Vco`).
    FmIn,
    /// Pulse-width modulation CV input (`Vco`).
    PwCv,
    /// Continuous or audio-rate modulation CV input (`Filter`, `Drive`, `Resonator`, `Vca`).
    Cv,
    /// Rhythmic ducking / sidechain trigger input (`Compressor`, `Bus`).
    SidechainTrig,
    /// Primary event stream input (`Transform`).
    MainIn,
    /// Secondary event or control stream input (`Transform` binary/sidechain ops).
    SideIn,
    /// Harmonic degree progression input (`Section`).
    HarmonyIn,
    /// Section transition roadmap input (`Section`).
    ScoreIn,
    /// Root generator activation input (`Notes`, `Euclidean`, `Transform`, `Split`, `Curve`, `Lfo`, `Env`).
    ScoreActivate,
}

/// Deterministic domain coercion applied at a valid `(OutPort -> InPort)` boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PortCoercion {
    /// Same-domain connection (`Score`, `Events`, `Control`, or `Audio`).
    Identity(SignalKind),
    /// `Events -> PitchCv`: note/degree pitch resolved to `1V/Oct` in active harmony.
    EventsToPitchCv,
    /// `Events -> TrigIn`: note/trigger onset gate + velocity.
    EventsToTrigGate,
    /// `Events -> Choke`: explicit voice-choke trigger stream.
    EventsToChoke,
    /// `Events -> SidechainTrig`: rhythmic ducking trigger stream.
    EventsToSidechain,
    /// `Control -> Cv / PitchCv / PwCv / TrigIn`: scalar control driving synthesis CV/gate.
    ControlToCv,
    /// `Audio -> FmIn / Cv / PitchCv / PwCv`: stereo audio downmixed to audio-rate modulation.
    AudioToModulation,
}

/// Return the [`SignalKind`] emitted by `(body, port)`, or `None` if `body` does not expose `port`.
pub fn out_port_signal(body: &NodeBody, port: OutPort) -> Option<SignalKind> {
    match (body, port) {
        (NodeBody::Section(_), OutPort::Out | OutPort::Activate) => Some(SignalKind::Score),
        (_, OutPort::Activate) => None,
        (
            NodeBody::Notes(_)
            | NodeBody::Euclidean(_)
            | NodeBody::Transform(_)
            | NodeBody::Variation(_)
            | NodeBody::Split(_),
            OutPort::Out,
        ) => Some(SignalKind::Events),
        (
            NodeBody::Curve(_) | NodeBody::Macro(_) | NodeBody::Env(_) | NodeBody::Lfo(_),
            OutPort::Out,
        ) => Some(SignalKind::Control),
        (NodeBody::Bus(bus), OutPort::Out) => match bus.role {
            BusRole::Group | BusRole::Return => Some(SignalKind::Audio),
            BusRole::Master => None,
        },
        (
            NodeBody::Vco(_)
            | NodeBody::Sampler(_)
            | NodeBody::Noise(_)
            | NodeBody::AudioIn(_)
            | NodeBody::Filter(_)
            | NodeBody::Drive(_)
            | NodeBody::LoFi(_)
            | NodeBody::Resonator(_)
            | NodeBody::Vca(_)
            | NodeBody::Eq(_)
            | NodeBody::Compressor(_)
            | NodeBody::Limiter(_)
            | NodeBody::Chorus(_)
            | NodeBody::Delay(_)
            | NodeBody::Reverb(_),
            OutPort::Out,
        ) => Some(SignalKind::Audio),
    }
}

/// Expected [`SignalKind`] on `Transform.SideIn` for binary/sidechain operators.
fn transform_side_in_domain(op: &TransformOp) -> Option<SignalKind> {
    match op {
        TransformOp::Follow { .. }
        | TransformOp::Shape
        | TransformOp::SamplePitch { .. }
        | TransformOp::Lock { .. } => Some(SignalKind::Control),
        TransformOp::Mask | TransformOp::Concat | TransformOp::Stack => Some(SignalKind::Events),
        TransformOp::Every { op: inner, .. } => transform_side_in_domain(inner),
        _ => None,
    }
}

/// Resolve the static [`PortCoercion`] for connecting `(from_body, from_port)` to `(to_body, to_port)`.
pub fn coerce_port(
    from_body: &NodeBody,
    from_port: OutPort,
    to_body: &NodeBody,
    to_port: InPort,
) -> Option<PortCoercion> {
    let signal = out_port_signal(from_body, from_port)?;

    // Score domain strictly separates roadmap transitions (`Out -> ScoreIn`) from
    // generator activations (`Activate -> ScoreActivate`).
    if signal == SignalKind::Score {
        return match (from_port, to_body, to_port) {
            (OutPort::Out, NodeBody::Section(_), InPort::ScoreIn) => {
                Some(PortCoercion::Identity(SignalKind::Score))
            }
            (
                OutPort::Activate,
                NodeBody::Notes(_)
                | NodeBody::Euclidean(_)
                | NodeBody::Transform(_)
                | NodeBody::Variation(_)
                | NodeBody::Split(_)
                | NodeBody::Curve(_)
                | NodeBody::Lfo(_)
                | NodeBody::Env(_),
                InPort::ScoreActivate,
            ) => Some(PortCoercion::Identity(SignalKind::Score)),
            _ => None,
        };
    }

    match (signal, to_body, to_port) {
        // Control -> any modulatable Param(ParamId) on any node (including Macro.Value).
        (SignalKind::Control, target, InPort::Param(pid)) => target
            .param_spec(pid)
            .filter(|spec| spec.is_modulatable())
            .map(|_| PortCoercion::Identity(SignalKind::Control)),

        // Control -> any modulatable WireParam on a wire terminating at `target`
        // (target wire existence and endpoint ownership are verified by `ProjectGraph`).
        (SignalKind::Control, target, InPort::WireParam { param, .. })
            if !matches!(target, NodeBody::Notes(_) | NodeBody::Curve(_)) =>
        {
            wire_param_specs()
                .iter()
                .chain(event_wire_param_specs())
                .any(|spec| spec.id == param && spec.is_modulatable())
                .then_some(PortCoercion::Identity(SignalKind::Control))
        }

        // Control -> Section.HarmonyIn.
        (SignalKind::Control, NodeBody::Section(_), InPort::HarmonyIn) => {
            Some(PortCoercion::Identity(SignalKind::Control))
        }

        // Events / Control -> Transform.{MainIn, SideIn} and Variation.MainIn.
        (SignalKind::Events, NodeBody::Transform(_) | NodeBody::Variation(_), InPort::MainIn) => {
            Some(PortCoercion::Identity(SignalKind::Events))
        }
        (sig, NodeBody::Transform(op), InPort::SideIn)
            if transform_side_in_domain(op) == Some(sig)
                || (sig == SignalKind::Events && matches!(op, TransformOp::Every { .. })) =>
        {
            Some(PortCoercion::Identity(sig))
        }

        // Events -> Split.Events and 1-wire voice-head Events input.
        (
            SignalKind::Events,
            NodeBody::Split(_)
            | NodeBody::Vco(_)
            | NodeBody::Sampler(_)
            | NodeBody::Env(_)
            | NodeBody::Resonator(_)
            | NodeBody::Noise(_),
            InPort::Events,
        ) => Some(PortCoercion::Identity(SignalKind::Events)),

        // Events coercions onto explicit cross-port synthesis, choke, compressor & bus ports.
        (
            SignalKind::Events,
            NodeBody::Vco(_) | NodeBody::Sampler(_) | NodeBody::Resonator(_),
            InPort::PitchCv,
        ) => Some(PortCoercion::EventsToPitchCv),
        (
            SignalKind::Events,
            NodeBody::Env(_) | NodeBody::Sampler(_) | NodeBody::Resonator(_) | NodeBody::Filter(_),
            InPort::TrigIn,
        ) => Some(PortCoercion::EventsToTrigGate),
        (
            SignalKind::Events,
            NodeBody::Env(_) | NodeBody::Sampler(_) | NodeBody::Resonator(_),
            InPort::Choke,
        ) => Some(PortCoercion::EventsToChoke),
        (SignalKind::Events, NodeBody::Compressor(_) | NodeBody::Bus(_), InPort::SidechainTrig) => {
            Some(PortCoercion::EventsToSidechain)
        }

        // Control -> continuous CV / pitch / PWM / trigger ports.
        (
            SignalKind::Control,
            NodeBody::Filter(_) | NodeBody::Drive(_) | NodeBody::Resonator(_) | NodeBody::Vca(_),
            InPort::Cv,
        )
        | (
            SignalKind::Control,
            NodeBody::Vco(_) | NodeBody::Sampler(_) | NodeBody::Resonator(_),
            InPort::PitchCv,
        )
        | (SignalKind::Control, NodeBody::Vco(_), InPort::PwCv)
        | (
            SignalKind::Control,
            NodeBody::Env(_) | NodeBody::Sampler(_) | NodeBody::Resonator(_),
            InPort::TrigIn,
        ) => Some(PortCoercion::ControlToCv),

        // Audio -> processor & bus AudioIn.
        (
            SignalKind::Audio,
            NodeBody::Filter(_)
            | NodeBody::Drive(_)
            | NodeBody::LoFi(_)
            | NodeBody::Resonator(_)
            | NodeBody::Vca(_)
            | NodeBody::Eq(_)
            | NodeBody::Compressor(_)
            | NodeBody::Limiter(_)
            | NodeBody::Chorus(_)
            | NodeBody::Delay(_)
            | NodeBody::Reverb(_)
            | NodeBody::Bus(_),
            InPort::AudioIn,
        ) => Some(PortCoercion::Identity(SignalKind::Audio)),

        // Audio -> audio-rate FM / ring-mod / filter-FM / CV ports.
        (SignalKind::Audio, NodeBody::Vco(_), InPort::FmIn | InPort::PwCv | InPort::PitchCv)
        | (SignalKind::Audio, NodeBody::Sampler(_) | NodeBody::Resonator(_), InPort::PitchCv)
        | (
            SignalKind::Audio,
            NodeBody::Filter(_) | NodeBody::Drive(_) | NodeBody::Resonator(_) | NodeBody::Vca(_),
            InPort::Cv,
        ) => Some(PortCoercion::AudioToModulation),

        _ => None,
    }
}

/// Statically validate whether `(from_body, from_port)` can connect to `(to_body, to_port)`.
#[inline]
pub fn can_connect(
    from_body: &NodeBody,
    from_port: OutPort,
    to_body: &NodeBody,
    to_port: InPort,
) -> bool {
    coerce_port(from_body, from_port, to_body, to_port).is_some()
}

/// Statically check whether `to_body` accepts any incoming connection on `to_port`.
///
/// Composes [`can_connect`] over zero-allocation canonical source emitters across all four
/// [`SignalKind`] domains so port-acceptance never drifts from [`coerce_port`].
pub fn accepts_in_port(to_body: &NodeBody, to_port: InPort) -> bool {
    use crate::graph::nodes::{MacroSpec, NotesSpec, SectionSpec};
    use crate::rack::VcoModule;

    let sec = NodeBody::Section(SectionSpec::default());
    let ev = NodeBody::Notes(NotesSpec::default());
    let ctl = NodeBody::Macro(MacroSpec {
        value: 0.0,
        bipolar: false,
    });
    let aud = NodeBody::Vco(VcoModule::default());

    can_connect(&sec, OutPort::Out, to_body, to_port)
        || can_connect(&sec, OutPort::Activate, to_body, to_port)
        || can_connect(&ev, OutPort::Out, to_body, to_port)
        || can_connect(&ctl, OutPort::Out, to_body, to_port)
        || can_connect(&aud, OutPort::Out, to_body, to_port)
}
