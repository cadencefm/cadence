//! The nodes of the material graph as a project file writes them.

use super::notes::{self, StepDto};
use crate::place::{At, Placed};
use crate::text::{ids, read_ids, Choice, Id, Text};
use cadence_id::NodeId;
use cadence_model::material::kind::ValueUnit;
use cadence_model::material::node::{Body, Node};
use cadence_model::material::nodes::Nodes;
use cadence_model::material::transform::{ArpMode, Transform};
use cadence_model::store::Fault;
use cadence_music::curve::{Point, ValueMode};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NodeDto {
    id: Id<NodeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<Text<120>>,
    body: BodyDto,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum BodyDto {
    Notes {
        length: u32,
        steps: Vec<StepDto>,
    },
    Rhythm {
        steps: Vec<bool>,
    },
    Values {
        unit: UnitDto,
        period: u32,
        mode: Choice<ValueMode>,
        points: Vec<PointDto>,
    },
    SeededValues {
        unit: UnitDto,
        period: u32,
        seed: u64,
        min: f32,
        max: f32,
    },
    Euclidean {
        pulses: u16,
        steps: u16,
        #[serde(default, skip_serializing_if = "is_unturned")]
        rotation: i16,
    },
    Apply {
        transform: TransformDto,
        #[serde(default, skip_serializing_if = "crate::json::is_false")]
        bypassed: bool,
        main: Id<NodeId>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        sides: Vec<Id<NodeId>>,
    },
    Variation {
        base: Id<NodeId>,
        changes: Vec<StepDto>,
    },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum UnitDto {
    Degrees,
    Normalized,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PointDto {
    step: u32,
    value: f32,
}

/// A transform with its settings. Its settings are written together and checked
/// together, since some are right only beside another: the ends of a fold window.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum TransformDto {
    Follow,
    Mask,
    Transpose {
        semitones: i16,
    },
    Velocity {
        scale: f32,
    },
    Shape,
    Control {
        target: Text<120>,
    },
    NotesFromValues {
        degree_offset: i16,
        velocity: f32,
        gate: f32,
    },
    TimeScale {
        num: u16,
        den: u16,
    },
    Swing {
        amount: f32,
    },
    Ratchet {
        count: u8,
    },
    Shift {
        steps: i32,
    },
    Reverse,
    Chance {
        probability: f32,
        seed: u32,
    },
    Every {
        interval: u16,
    },
    Arp {
        mode: Choice<ArpMode>,
        rate: u8,
    },
    RangeFold {
        low_midi: u8,
        high_midi: u8,
    },
    Concat,
    Stack,
}

fn is_unturned(rotation: &i16) -> bool {
    *rotation == 0
}

/// Every node, in the order the graph keeps them.
pub(crate) fn write(nodes: &Nodes) -> Vec<NodeDto> {
    nodes.iter().map(NodeDto::from).collect()
}

/// The graph the nodes of a file make.
pub(crate) fn read(nodes: &[NodeDto], at: &At<'_>) -> Result<Nodes, Fault> {
    let read = at.each(nodes, NodeDto::read)?;
    Nodes::new(read).at(at)
}

impl From<&Node> for NodeDto {
    fn from(node: &Node) -> Self {
        Self {
            id: Id::from(node.id()),
            name: node.name().map(Text::from),
            body: BodyDto::from(node.body()),
        }
    }
}

impl NodeDto {
    fn read(&self, at: &At<'_>) -> Result<Node, Fault> {
        let id = self.id.read(&at.key("id"))?;
        let name = match &self.name {
            Some(name) => Some(name.read(&at.key("name"))?),
            None => None,
        };
        let body = at.key("body");
        Node::new(id, name, self.body.read(&body)?).at(&body)
    }
}

impl From<&Body> for BodyDto {
    fn from(body: &Body) -> Self {
        match body {
            Body::Notes {
                length_steps,
                written,
            } => Self::Notes {
                length: *length_steps,
                steps: notes::write(written),
            },
            Body::Rhythm { steps } => Self::Rhythm {
                steps: steps.clone(),
            },
            Body::Values {
                unit,
                period,
                mode,
                points,
            } => Self::Values {
                unit: UnitDto::from(*unit),
                period: *period,
                mode: Choice::from(*mode),
                points: points
                    .iter()
                    .map(|&Point { step, value }| PointDto { step, value })
                    .collect(),
            },
            Body::SeededValues {
                unit,
                period,
                seed,
                min,
                max,
            } => Self::SeededValues {
                unit: UnitDto::from(*unit),
                period: *period,
                seed: *seed,
                min: *min,
                max: *max,
            },
            Body::Euclidean {
                pulses,
                steps,
                rotation,
            } => Self::Euclidean {
                pulses: *pulses,
                steps: *steps,
                rotation: *rotation,
            },
            Body::Apply {
                transform,
                bypassed,
                main,
                sides,
            } => Self::Apply {
                transform: TransformDto::from(transform),
                bypassed: *bypassed,
                main: Id::from(*main),
                sides: ids(sides.iter().copied()),
            },
            Body::Variation { base, changes } => Self::Variation {
                base: Id::from(*base),
                changes: notes::write(changes),
            },
        }
    }
}

impl BodyDto {
    fn read(&self, at: &At<'_>) -> Result<Body, Fault> {
        Ok(match self {
            Self::Notes { length, steps } => Body::Notes {
                length_steps: *length,
                written: at.under(&["notes", "steps"], |at| notes::read(steps, at))?,
            },
            Self::Rhythm { steps } => Body::Rhythm {
                steps: steps.clone(),
            },
            Self::Values {
                unit,
                period,
                mode,
                points,
            } => Body::Values {
                unit: ValueUnit::from(*unit),
                period: *period,
                mode: at.under(&["values", "mode"], |at| mode.read(at))?,
                points: points
                    .iter()
                    .map(|&PointDto { step, value }| Point { step, value })
                    .collect(),
            },
            Self::SeededValues {
                unit,
                period,
                seed,
                min,
                max,
            } => Body::SeededValues {
                unit: ValueUnit::from(*unit),
                period: *period,
                seed: *seed,
                min: *min,
                max: *max,
            },
            Self::Euclidean {
                pulses,
                steps,
                rotation,
            } => Body::Euclidean {
                pulses: *pulses,
                steps: *steps,
                rotation: *rotation,
            },
            Self::Apply {
                transform,
                bypassed,
                main,
                sides,
            } => Body::Apply {
                transform: at.under(&["apply", "transform"], |at| transform.read(at))?,
                bypassed: *bypassed,
                main: at.under(&["apply", "main"], |at| main.read(at))?,
                sides: at.under(&["apply", "sides"], |at| read_ids(sides, at))?,
            },
            Self::Variation { base, changes } => Body::Variation {
                base: at.under(&["variation", "base"], |at| base.read(at))?,
                changes: at.under(&["variation", "changes"], |at| notes::read(changes, at))?,
            },
        })
    }
}

impl From<ValueUnit> for UnitDto {
    fn from(unit: ValueUnit) -> Self {
        match unit {
            ValueUnit::Degrees => Self::Degrees,
            ValueUnit::Normalized => Self::Normalized,
        }
    }
}

impl From<UnitDto> for ValueUnit {
    fn from(unit: UnitDto) -> Self {
        match unit {
            UnitDto::Degrees => Self::Degrees,
            UnitDto::Normalized => Self::Normalized,
        }
    }
}

impl From<&Transform> for TransformDto {
    fn from(transform: &Transform) -> Self {
        match *transform {
            Transform::Follow => Self::Follow,
            Transform::Mask => Self::Mask,
            Transform::Transpose { semitones } => Self::Transpose { semitones },
            Transform::Velocity { scale } => Self::Velocity { scale },
            Transform::Shape => Self::Shape,
            Transform::Control { ref target } => Self::Control {
                target: Text::from(target),
            },
            Transform::NotesFromValues {
                degree_offset,
                velocity,
                gate,
            } => Self::NotesFromValues {
                degree_offset,
                velocity: velocity.as_f32(),
                gate: gate.as_f32(),
            },
            Transform::TimeScale { num, den } => Self::TimeScale { num, den },
            Transform::Swing { amount } => Self::Swing { amount },
            Transform::Ratchet { count } => Self::Ratchet { count },
            Transform::Shift { steps } => Self::Shift { steps },
            Transform::Reverse => Self::Reverse,
            Transform::Chance { probability, seed } => Self::Chance { probability, seed },
            Transform::Every { interval } => Self::Every { interval },
            Transform::Arp { mode, rate } => Self::Arp {
                mode: Choice::from(mode),
                rate,
            },
            Transform::RangeFold {
                low_midi,
                high_midi,
            } => Self::RangeFold {
                low_midi,
                high_midi,
            },
            Transform::Concat => Self::Concat,
            Transform::Stack => Self::Stack,
        }
    }
}

impl TransformDto {
    fn read(&self, at: &At<'_>) -> Result<Transform, Fault> {
        Ok(match *self {
            Self::Follow => Transform::Follow,
            Self::Mask => Transform::Mask,
            Self::Transpose { semitones } => Transform::Transpose { semitones },
            Self::Velocity { scale } => Transform::Velocity { scale },
            Self::Shape => Transform::Shape,
            Self::Control { ref target } => Transform::Control {
                target: at.under(&["control", "target"], |at| target.read(at))?,
            },
            Self::NotesFromValues {
                degree_offset,
                velocity,
                gate,
            } => {
                let settings = at.key("notes_from_values");
                Transform::NotesFromValues {
                    degree_offset,
                    velocity: notes::velocity(velocity, &settings.key("velocity"))?,
                    gate: notes::gate(gate, &settings.key("gate"))?,
                }
            }
            Self::TimeScale { num, den } => Transform::TimeScale { num, den },
            Self::Swing { amount } => Transform::Swing { amount },
            Self::Ratchet { count } => Transform::Ratchet { count },
            Self::Shift { steps } => Transform::Shift { steps },
            Self::Reverse => Transform::Reverse,
            Self::Chance { probability, seed } => Transform::Chance { probability, seed },
            Self::Every { interval } => Transform::Every { interval },
            Self::Arp { ref mode, rate } => Transform::Arp {
                mode: at.under(&["arp", "mode"], |at| mode.read(at))?,
                rate,
            },
            Self::RangeFold {
                low_midi,
                high_midi,
            } => Transform::RangeFold {
                low_midi,
                high_midi,
            },
            Self::Concat => Transform::Concat,
            Self::Stack => Transform::Stack,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_model::material::transform::TransformKind;
    use cadence_music::note::{NoteGate, Velocity};
    use cadence_notation::name;

    fn every_transform() -> Vec<Transform> {
        vec![
            Transform::Follow,
            Transform::Mask,
            Transform::Transpose { semitones: -5 },
            Transform::Velocity { scale: 0.5 },
            Transform::Shape,
            Transform::Control {
                target: name!("cutoff"),
            },
            Transform::NotesFromValues {
                degree_offset: -7,
                velocity: Velocity::new(0.6).unwrap(),
                gate: NoteGate::new(1.5).unwrap(),
            },
            Transform::TimeScale { num: 3, den: 2 },
            Transform::Swing { amount: 0.2 },
            Transform::Ratchet { count: 3 },
            Transform::Shift { steps: -4 },
            Transform::Reverse,
            Transform::Chance {
                probability: 0.4,
                seed: 9,
            },
            Transform::Every { interval: 3 },
            Transform::Arp {
                mode: ArpMode::UpDown,
                rate: 2,
            },
            Transform::RangeFold {
                low_midi: 40,
                high_midi: 72,
            },
            Transform::Concat,
            Transform::Stack,
        ]
    }

    #[test]
    fn every_transform_is_written_under_its_kinds_name_and_reads_back() {
        let all = every_transform();
        let kinds: Vec<_> = all.iter().map(Transform::kind).collect();
        assert_eq!(kinds, TransformKind::ALL);
        for transform in all {
            let written = serde_json::to_value(TransformDto::from(&transform)).unwrap();
            let name = match &written {
                serde_json::Value::String(name) => name.as_str(),
                serde_json::Value::Object(settings) => settings.keys().next().unwrap(),
                other => panic!("a transform is written as a name or under one, not {other}"),
            };
            assert_eq!(name, transform.kind().slug());
            let read: TransformDto = serde_json::from_value(written).unwrap();
            assert_eq!(read.read(&At::ROOT), Ok(transform));
        }
    }

    #[test]
    fn a_transform_is_checked_whole_where_its_settings_meet() {
        let folded: TransformDto =
            serde_json::from_str(r#"{"range_fold": {"low_midi": 72, "high_midi": 40}}"#).unwrap();
        let body = BodyDto::Apply {
            transform: folded,
            bypassed: false,
            main: Id::from(NodeId::FIRST),
            sides: Vec::new(),
        };
        let node = NodeDto {
            id: Id::from(NodeId::new(2).unwrap()),
            name: None,
            body,
        };
        let fault = node.read(&At::ROOT.key("nodes").index(1)).unwrap_err();
        assert_eq!(crate::place::dotted(&fault.at), "nodes[1].body");
        assert!(
            matches!(fault.why, cadence_model::store::Why::Node(_)),
            "{:?}",
            fault.why
        );
    }
}
