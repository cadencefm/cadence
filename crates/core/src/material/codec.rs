//! Flat JSON document serialization and deserialization for `Project` + `LiveFlags`.

use super::{LiveFlags, Project};
use anyhow::{Context, Result};
use serde::Serialize;

/// Serialize an authored `Project` and its live mute/solo `LiveFlags` into one
/// flat JSON document in struct field order, omitting `flags` when empty.
pub fn write_document_json(buf: &mut Vec<u8>, project: &Project, flags: &LiveFlags) -> Result<()> {
    let mut pruned = flags.clone();
    project.prune_flags(&mut pruned);
    #[derive(Serialize)]
    struct DocumentOut<'a> {
        #[serde(flatten)]
        project: &'a Project,
        #[serde(skip_serializing_if = "LiveFlags::is_empty")]
        flags: &'a LiveFlags,
    }
    serde_json::to_writer_pretty(
        &mut *buf,
        &DocumentOut {
            project,
            flags: &pruned,
        },
    )?;
    buf.push(b'\n');
    Ok(())
}

/// Deserialize a flat JSON document into `(Project, LiveFlags)`, rejecting any
/// unknown fields or invalid flag references.
pub fn parse_document_json(bytes: &[u8]) -> Result<(Project, LiveFlags)> {
    let mut map: serde_json::Map<String, serde_json::Value> =
        serde_json::from_slice(bytes).context("Invalid retained-material project")?;
    let flags: LiveFlags = match map.remove("flags") {
        Some(raw) => serde_json::from_value(raw).context("Invalid live flags")?,
        None => LiveFlags::default(),
    };
    let project: Project = serde_json::from_value(serde_json::Value::Object(map))
        .context("Invalid retained-material project")?;
    project.validate()?;
    project.validate_flags(&flags)?;
    Ok((project, flags))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::{
        ContextMode, Edit, InstrumentInstance, Lane, Node, NodeBody, Placement, Section,
        SectionInstance, TransformOp, VoiceSlots, VERSION,
    };
    use crate::mixer::{Channel, ChannelKind};
    use crate::music::NoteEvent;
    use crate::params::{NodeParam, ParamAddress, VoiceSlotParam};
    use crate::rack::RackPatch;

    #[test]
    fn json_codec_roundtrips_arrangement_space_project_and_flags() {
        let mut p = Project::empty();
        p.version = VERSION;
        p.bars = 4;
        p.feel = Some(0.18);
        p.mixer
            .channels
            .push(Channel::new(1, ChannelKind::Audio, "Lead"));
        p.instruments.push(InstrumentInstance {
            id: 10,
            name: "Lead".into(),
            rack: RackPatch::default_synth(),
            channel: 1,
        });
        p.nodes.push(Node::named(
            100,
            "Motif",
            NodeBody::Notes {
                length_steps: 4,
                events: vec![NoteEvent::degree(0, 1).with_gate(2.0)],
            },
        ));
        p.nodes.push(Node::new(
            101,
            NodeBody::Apply {
                op: TransformOp::Velocity { scale: 0.75 },
                bypassed: false,
                main: 100,
                side: Vec::new(),
            },
        ));
        let mut lane = Lane::new(20, "Lead", 10);
        lane.voice = VoiceSlots {
            transpose: Some(-12),
            dynamics: Some(0.9),
            feel: None,
        };
        let mut place = Placement::new(30, 101, 0, 64);
        place.context = ContextMode::Instance(40);
        lane.placements.push(place);
        p.lanes.push(lane);

        let mut sec = Section::new(35, "Chorus", 32);
        sec.conductor.tempo = Some(128.0);
        sec.conductor.feel = Some(0.0);
        sec.values.push((
            ParamAddress::Node {
                node: 101,
                param: NodeParam::Velocity,
            },
            1.25,
        ));
        sec.values.push((
            ParamAddress::Lane {
                lane: 20,
                slot: VoiceSlotParam::Dynamics,
            },
            0.8,
        ));
        p.sections.push(sec);
        p.instances.push(SectionInstance::new(40, 35, 32));

        let mut flags = LiveFlags::default();
        flags.muted_lanes.insert(20);

        let mut buf = Vec::new();
        write_document_json(&mut buf, &p, &flags).unwrap();
        let (parsed, parsed_flags) = parse_document_json(&buf).unwrap();
        assert_eq!(parsed, p);
        assert_eq!(parsed_flags, flags);

        // Removing instance 40 resets `ContextMode::Instance(40)` to `ContextMode::Follow`.
        p.apply_transaction_validated(&[Edit::RemoveInstance { id: 40 }])
            .unwrap();
        assert_eq!(p.lanes[0].placements[0].context, ContextMode::Follow);

        // Removing the only placement pointing at unnamed node 101 collects 101 via GC
        // while keeping named node 100 intact.
        p.apply_transaction_validated(&[Edit::RemovePlacement { id: 30 }])
            .unwrap();
        assert!(p.node(101).is_none());
        assert!(p.node(100).is_some());
    }
}
