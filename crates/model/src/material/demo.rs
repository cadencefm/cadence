//! Built-in empty and self-contained demo `Project` constructors.

use super::{
    Lane, Launchable, LiveTiming, Modulation, Node, NodeBody, Placement, Project, Section,
    SectionInstance, TransformOp, ValuePoint, ValueUnit, DEFAULT_PROJECT_BPM, VERSION,
};
use cadence_music::event::NoteGate;
use cadence_music::event::Velocity;
use cadence_sound::mixer::{Duck, EffectDevice, OutParam, Rack, RackRef};
use cadence_music::event::NoteEvent;
use cadence_music::time::TimeSignature;
use crate::params::ParamRef;
use cadence_sound::mixer::ValueMode;
use cadence_sound::rack::RackPatch;
use cadence_music::time::EndRule;

impl Project {
    pub fn empty() -> Self {
        Self {
            version: VERSION,
            title: crate::domain::SongName::parse("Untitled").expect("valid project title"),
            bpm: cadence_music::tempo::Bpm::clamped(DEFAULT_PROJECT_BPM),
            time_signature: TimeSignature::COMMON,
            root_midi: 62,
            scale: vec![0, 2, 3, 5, 7, 8, 10],
            bars: cadence_music::tempo::BarCount::default(),
            harmony: None,
            feel: None,
            nodes: Vec::new(),
            racks: Vec::new(),
            master: Rack::master(),
            lanes: Vec::new(),
            sections: Vec::new(),
            instances: Vec::new(),
            ducks: Vec::new(),
            modulations: Vec::new(),
            macros: Vec::new(),
            timing: LiveTiming::default(),
            // A new, empty song keeps playing past its end.
            end: EndRule::Continue,
            groove_bank: None,
        }
    }

    /// Empty project pre-populated with user preferences (`default_bpm`, `default_root_midi`, `default_scale`).
    pub fn empty_with_config(config: &crate::config::UserConfig) -> Self {
        use crate::config::{MAX_DEFAULT_ROOT_MIDI, MIN_DEFAULT_ROOT_MIDI};
        let mut project = Self::empty();
        if config.default_bpm.is_finite() {
            project.bpm = cadence_music::tempo::Bpm::clamped(config.default_bpm);
        }
        project.root_midi = config
            .default_root_midi
            .clamp(MIN_DEFAULT_ROOT_MIDI, MAX_DEFAULT_ROOT_MIDI);
        if let Some(scale) = cadence_music::scale::named_scale(&config.default_scale) {
            project.scale = scale;
        }
        project
    }

    /// Small self-contained construction example. Root demo builders may extend
    /// it, but no sample assets or external plugin are required to play it.
    pub fn demo() -> Self {
        let mut project = Self::empty();
        project.title =
            crate::domain::SongName::parse("Material Sketch").expect("valid demo title");
        project.end = EndRule::Loop;
        project.bpm = cadence_music::tempo::Bpm::clamped(136.0);

        let motif_events: Vec<NoteEvent> = [0, 2, 4, 7, 6]
            .into_iter()
            .enumerate()
            .map(|(step, degree)| {
                NoteEvent::degree(step as u32, degree + 1)
                    .with_velocity(Velocity::clamped(0.78))
                    .with_gate(NoteGate::clamped(0.68))
            })
            .collect();
        let pulse_events: Vec<NoteEvent> = (0..16u32)
            .filter(|i| i % 4 == 0)
            .map(|step| NoteEvent::degree(step, 1).with_velocity(Velocity::clamped(0.92)))
            .collect();

        project.nodes = vec![
            Node::named(
                1,
                "Motif",
                NodeBody::Notes {
                    length_steps: 5,
                    events: motif_events,
                },
            ),
            Node::named(
                2,
                "Harmony",
                NodeBody::Values {
                    unit: ValueUnit::Degrees,
                    period: 64,
                    mode: ValueMode::Hold,
                    points: vec![
                        ValuePoint {
                            step: 0,
                            value: 0.0,
                        },
                        ValuePoint {
                            step: 24,
                            value: -2.0,
                        },
                        ValuePoint {
                            step: 32,
                            value: 2.0,
                        },
                        ValuePoint {
                            step: 56,
                            value: -1.0,
                        },
                    ],
                },
            ),
            Node::named(
                3,
                "Offbeats",
                NodeBody::Rhythm {
                    steps: (0..16).map(|i| i % 4 == 2).collect(),
                },
            ),
            Node::named(
                4,
                "Moving lead",
                NodeBody::Apply {
                    op: TransformOp::Follow,
                    bypassed: false,
                    main: 1,
                    side: vec![2],
                },
            ),
            Node::named(
                5,
                "Bass notes",
                NodeBody::Apply {
                    op: TransformOp::NotesFromValues {
                        degree_offset: -14,
                        velocity: Velocity::clamped(0.84),
                        gate: NoteGate::clamped(1.1),
                    },
                    bypassed: false,
                    main: 2,
                    side: vec![3],
                },
            ),
            Node::named(
                6,
                "Pulse",
                NodeBody::Notes {
                    length_steps: 16,
                    events: pulse_events,
                },
            ),
            Node::named(
                7,
                "Energy",
                NodeBody::Values {
                    unit: ValueUnit::Normalized,
                    period: 256,
                    mode: ValueMode::Ramp,
                    points: vec![
                        ValuePoint {
                            step: 0,
                            value: 0.65,
                        },
                        ValuePoint {
                            step: 64,
                            value: 0.8,
                        },
                        ValuePoint {
                            step: 128,
                            value: 1.0,
                        },
                        ValuePoint {
                            step: 240,
                            value: 0.75,
                        },
                    ],
                },
            ),
            Node::named(
                8,
                "Pan variation",
                NodeBody::SeededValues {
                    unit: ValueUnit::Normalized,
                    period: 16,
                    seed: 771,
                    min: 0.26,
                    max: 0.74,
                },
            ),
            Node::named(
                9,
                "Moving",
                NodeBody::Apply {
                    op: TransformOp::Control {
                        target: "pan".into(),
                    },
                    bypassed: false,
                    main: 4,
                    side: vec![8],
                },
            ),
        ];

        let saw = Rack::voice(1, "Saw", RackPatch::demo_lead())
            .with_output(RackRef::Rack(4))
            .expect("valid demo saw output");
        let bass_rack = Rack::voice(2, "Low voice", RackPatch::demo_bass())
            .with_output(RackRef::Rack(4))
            .expect("valid demo bass output");
        let kick = Rack::voice(3, "Kick", RackPatch::demo_kick());
        let music = Rack::bus(4, "Music")
            .with_out_gain(0.8)
            .and_then(|r| r.with_send(5, 0.24))
            .expect("valid demo music bus");
        let mut echo = Rack::return_rack(5, "Echo")
            .with_out_gain(0.25)
            .expect("valid demo echo gain");
        echo.chain.push(EffectDevice::delay(1));

        project.racks = vec![saw, bass_rack, kick, music, echo];
        project
            .master
            .set_out_gain(0.82)
            .expect("valid demo master gain");

        let mut lead = Lane::new(1, "Lead", 1);
        lead.launch = vec![Launchable::new(1), Launchable::new(9)];
        lead.placements = vec![Placement::new(1, 1, 0, 64), Placement::new(2, 9, 64, 192)];

        let mut bass = Lane::new(2, "Bass", 2);
        bass.launch.push(Launchable::new(5));
        bass.placements.push(Placement::new(3, 5, 64, 192));

        let mut drums = Lane::new(3, "Drums", 3);
        drums.launch.push(Launchable::new(6));
        drums.placements.push(Placement::new(4, 6, 64, 192));

        project.lanes = vec![lead, bass, drums];
        project.sections = vec![Section::new(1, "Seed", 64), Section::new(2, "Motion", 192)];
        project.instances = vec![
            SectionInstance::new(1, 1, 0),
            SectionInstance::new(2, 2, 64),
        ];
        project.modulations.push(Modulation {
            id: 1,
            name: "Music contour".into(),
            target: ParamRef::Out {
                rack: RackRef::Rack(4),
                param: OutParam::Gain,
            },
            node: 7,
        });
        project.ducks.push(
            Duck::new(1, "Kick breath", 3, RackRef::Rack(4), 0.72, 170.0).expect("valid demo duck"),
        );
        project
    }
}
