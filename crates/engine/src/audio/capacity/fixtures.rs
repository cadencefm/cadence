//! Fixed musical workloads stay comparable when the authoring limits change.
use super::Session;
use anyhow::{ensure, Result};
use cadence_core::{
    domain::{BarCount, Bpm, NoteGate},
    material::{Lane, Node, NodeBody, Placement, Project},
    mixer::{EffectDevice, Rack, RackRef, RackSend},
    music::{ChordTone, NoteEvent, Pitch},
    rack::RackPatch,
    sampler::SampleLibrary,
};
use std::path::Path;

pub(super) fn song(name: &'static str, path: &Path, start: u64) -> Result<Session> {
    let (project, flags) = cadence_formats::project::load_document(path)?;
    ensure!(
        start < project.arrangement_steps() as u64,
        "Start step outside arrangement"
    );
    let mut session = Session {
        flags,
        start,
        ..Session::new(name, project)
    };
    let score = session.compile()?;
    let mut library = SampleLibrary::from_roots_only(&[], Some(path));
    session.samples = super::super::build_sample_bank(&score, &mut library)?;
    Ok(session)
}

#[derive(Clone, Copy)]
pub(super) struct Parts {
    racks: usize,
    lanes: usize,
    routed: bool,
    tones: usize,
    gate: f32,
}

impl Parts {
    pub(super) fn dry(racks: usize, lanes: usize) -> Self {
        Self {
            racks,
            lanes,
            routed: false,
            tones: 1,
            gate: 3.5,
        }
    }

    pub(super) fn routed(lanes: usize) -> Self {
        Self {
            routed: true,
            ..Self::dry(16, lanes)
        }
    }

    pub(super) fn chord(tones: usize, gate: f32) -> Self {
        Self {
            tones,
            gate,
            ..Self::routed(32)
        }
    }

    pub(super) fn session(self, name: &'static str) -> Session {
        let mut project = Project::empty();
        project.bpm = Bpm::new(120.).unwrap();
        project.bars = BarCount::new(16).unwrap();
        for i in 0..self.racks as u64 {
            let mut rack =
                Rack::voice(i + 1, format!("Part {}", i + 1), RackPatch::default_synth());
            rack.out.gain = if self.tones > 1 { 0.012 } else { 0.035 };
            if self.routed {
                rack.out.output = RackRef::Rack(100 + i % 4);
                rack.out.sends.push(RackSend {
                    target: 110 + i % 4,
                    amount: 0.18,
                });
                rack.chain.push(EffectDevice::eq(300 + i));
            }
            project.racks.push(rack);
        }
        if self.routed {
            for i in 0..4 {
                let mut bus = Rack::bus(100 + i, format!("Bus {i}"));
                bus.chain.push(EffectDevice::drive(400 + i));
                project.racks.push(bus);
                let mut ret = Rack::return_rack(110 + i, format!("Return {i}"));
                ret.chain.push(EffectDevice::chorus(410 + i));
                project.racks.push(ret);
            }
        }
        // Every lane attacks on the beat. Only the gate changes in the release overlap pair.
        let gate = NoteGate::new(self.gate).unwrap();
        for i in 0..self.lanes {
            let id = 2000 + i as u64;
            let events = (0..4)
                .map(|beat| {
                    let pitch = 40 + ((i * 7 + beat * 3) % 41) as u8;
                    let mut event = NoteEvent::midi(beat as u32 * 4, pitch).with_gate(gate);
                    for extra in 1..self.tones {
                        event.chord.push(ChordTone {
                            pitch: Pitch::Midi(44 + ((3 * i + 7 * extra) % 51) as u8),
                            velocity: event.velocity,
                            gate,
                        });
                    }
                    event
                })
                .collect();
            project.nodes.push(Node::named(
                id,
                format!("Phrase {i}"),
                NodeBody::Notes {
                    length_steps: 16,
                    events,
                },
            ));
            let mut lane = Lane::new(
                3000 + i as u64,
                format!("Line {i}"),
                1 + (i % self.racks) as u64,
            );
            lane.placements
                .push(Placement::new(4000 + i as u64, id, 0, 256));
            project.lanes.push(lane);
        }
        Session::new(name, project)
    }
}
