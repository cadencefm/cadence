//! The song a session starts with when it is given none: a lead, a bass and a kick, a
//! group the first two play into, and an echo. It is made the way any song is made,
//! one change after another.

use crate::address::Address;
use crate::arrangement::item::{Item, Play, What};
use crate::arrangement::lane::{self, Lane};
use crate::arrangement::section::{Instance, Section};
use crate::arrangement::{self, SheetRef};
use crate::material::kind::ValueUnit;
use crate::material::node::{Body, Node, NodeName};
use crate::material::nodes;
use crate::material::transform::{ControlName, Transform};
use crate::modulation::{self, Modulation};
use crate::project::{Edit, Project};
use crate::song;
use cadence_id::{id, ItemId, LaneId, NodeId, RackId, SectionId};
use cadence_music::curve::{Point, ValueMode};
use cadence_music::note::{Note, NoteGate, Tone, Velocity};
use cadence_music::pitch::Pitch;
use cadence_music::time::EndRule;
use cadence_notation::name;
use cadence_sound::instrument::Instrument;
use cadence_sound::mixer::{
    self, Duck, EffectDevice, EffectKindTag, MixerParam, Rack, StripParam, StripRef,
};

const MOTIF: NodeId = id!(NodeId(1));
const HARMONY: NodeId = id!(NodeId(2));
const OFFBEATS: NodeId = id!(NodeId(3));
const MOVING_LEAD: NodeId = id!(NodeId(4));
const BASS_NOTES: NodeId = id!(NodeId(5));
const PULSE: NodeId = id!(NodeId(6));
const ENERGY: NodeId = id!(NodeId(7));
const PAN_VARIATION: NodeId = id!(NodeId(8));
const MOVING: NodeId = id!(NodeId(9));

const SAW: RackId = id!(RackId(1));
const LOW_VOICE: RackId = id!(RackId(2));
const KICK: RackId = id!(RackId(3));
const MUSIC: RackId = id!(RackId(4));
const ECHO: RackId = id!(RackId(5));

const LEAD: LaneId = id!(LaneId(1));
const BASS: LaneId = id!(LaneId(2));
const DRUMS: LaneId = id!(LaneId(3));

const SEED: SectionId = id!(SectionId(1));
const MOTION: SectionId = id!(SectionId(2));
/// The seed is four bars, and the motion the twelve after it.
const SEED_STEPS: u32 = 64;
const MOTION_STEPS: u32 = 192;

fn node(id: NodeId, name: NodeName, body: Body) -> Edit {
    let node = Node::new(id, Some(name), body);
    nodes::Edit::Add(node.expect("a node of the sketch is well formed")).into()
}

fn curve(unit: ValueUnit, mode: ValueMode, period: u32, points: &[(u32, f32)]) -> Body {
    let points = points.iter().map(|&(step, value)| Point { step, value });
    Body::Values {
        unit,
        period,
        mode,
        points: points.collect(),
    }
}

fn apply(transform: Transform, main: NodeId, side: NodeId) -> Body {
    Body::Apply {
        transform,
        bypassed: false,
        main,
        sides: vec![side],
    }
}

/// Nine nodes: a motif that follows a harmony, bass notes made of the same harmony on
/// the offbeats, a pulse, and the curves that move the pan and the group's level.
fn material() -> [Edit; 9] {
    let motif = (0..).zip([1, 3, 5, 8, 7]).map(|(step, degree)| {
        let tone = Tone {
            pitch: Pitch::degree(degree),
            velocity: Velocity::clamped(0.78),
            gate: NoteGate::clamped(0.68),
        };
        (step, Note::new(tone))
    });
    let motif = Body::Notes {
        length_steps: 5,
        written: motif.collect(),
    };
    let harmony = [(0, 0.0), (24, -2.0), (32, 2.0), (56, -1.0)];
    let harmony = curve(ValueUnit::Degrees, ValueMode::Hold, 64, &harmony);
    let offbeats = Body::Rhythm {
        steps: (0..16).map(|step| step % 4 == 2).collect(),
    };
    let bass_notes = Transform::NotesFromValues {
        degree_offset: -14,
        velocity: Velocity::clamped(0.84),
        gate: NoteGate::clamped(1.1),
    };
    let pulse = Note::new(Tone {
        velocity: Velocity::clamped(0.92),
        ..Tone::default()
    });
    let pulse = Body::Notes {
        length_steps: 16,
        written: (0..16).step_by(4).map(|step| (step, pulse)).collect(),
    };
    let energy = [(0, 0.65), (64, 0.8), (128, 1.0), (240, 0.75)];
    let energy = curve(ValueUnit::Normalized, ValueMode::Ramp, 256, &energy);
    let pan_variation = Body::SeededValues {
        unit: ValueUnit::Normalized,
        period: 16,
        seed: 771,
        min: 0.26,
        max: 0.74,
    };
    let pan = Transform::Control {
        target: ControlName::new("pan").expect("a control name"),
    };
    [
        node(MOTIF, name!("Motif"), motif),
        node(HARMONY, name!("Harmony"), harmony),
        node(OFFBEATS, name!("Offbeats"), offbeats),
        node(
            MOVING_LEAD,
            name!("Moving lead"),
            apply(Transform::Follow, MOTIF, HARMONY),
        ),
        node(
            BASS_NOTES,
            name!("Bass notes"),
            apply(bass_notes, HARMONY, OFFBEATS),
        ),
        node(PULSE, name!("Pulse"), pulse),
        node(ENERGY, name!("Energy"), energy),
        node(PAN_VARIATION, name!("Pan variation"), pan_variation),
        node(
            MOVING,
            name!("Moving"),
            apply(pan, MOVING_LEAD, PAN_VARIATION),
        ),
    ]
}

fn gain(strip: StripRef, value: f32) -> Edit {
    let param = StripParam::Gain;
    Edit::set(Address::Mixer(MixerParam::Strip { strip, param }), value)
}

/// Three racks that play, a group the lead and the bass play into, and an echo the
/// group sends to. The kick opens the group's level as it lands.
fn racks() -> [Edit; 13] {
    let group = StripRef::Rack(MUSIC);
    let send = MixerParam::Send {
        rack: MUSIC,
        target: ECHO,
    };
    let delay = mixer::Edit::AddEffect {
        strip: StripRef::Rack(ECHO),
        effect: EffectDevice::of(id!(EffectId(1)), name!("Delay"), EffectKindTag::Delay),
        slot: None,
    };
    let breath = Duck::new(
        id!(DuckId(1)),
        name!("Kick breath"),
        DRUMS,
        group,
        0.72,
        170.0,
    );
    let playing =
        |rack, name, instrument| mixer::Edit::AddRack(Rack::playing(rack, name, instrument));
    let into_group = |rack| mixer::Edit::Output { rack, to: group };
    [
        playing(SAW, name!("Saw"), Instrument::demo_lead()).into(),
        playing(LOW_VOICE, name!("Low voice"), Instrument::demo_bass()).into(),
        playing(KICK, name!("Kick"), Instrument::demo_kick()).into(),
        mixer::Edit::AddRack(Rack::empty(MUSIC, name!("Music"))).into(),
        mixer::Edit::AddRack(Rack::empty(ECHO, name!("Echo"))).into(),
        into_group(SAW).into(),
        into_group(LOW_VOICE).into(),
        gain(group, 0.8),
        Edit::set(Address::Mixer(send), 0.24),
        gain(StripRef::Rack(ECHO), 0.25),
        delay.into(),
        gain(StripRef::Master, 0.82),
        mixer::Edit::PutDuck(breath.expect("a duck of the sketch is in range")).into(),
    ]
}

fn launch(lane: LaneId, node: NodeId) -> Edit {
    let edit = lane::Edit::Launch(lane::Launch::of(node));
    arrangement::Edit::Lane { lane, edit }.into()
}

fn item(id: ItemId, lane: LaneId, node: NodeId, start: u32, length: u32) -> Edit {
    let play = What::Play(Play::of(node));
    let item = Item::new(id, lane, start as i32, length, play);
    let item = item.expect("an item of the sketch is in the song");
    let at = SheetRef::Song;
    arrangement::Edit::AddItem { at, item }.into()
}

/// Three lanes over two sections: the motif alone for the seed, then everything.
fn arranged() -> [Edit; 15] {
    let lane = |lane, name, rack| arrangement::Edit::AddLane(Lane::new(lane, name, rack));
    let seed = Section::new(SEED, name!("Seed"), SEED_STEPS);
    let motion = Section::new(MOTION, name!("Motion"), MOTION_STEPS);
    let first = Instance::new(id!(InstanceId(1)), SEED, 0);
    let second = Instance::new(id!(InstanceId(2)), MOTION, SEED_STEPS);
    let later = |id, lane, node| item(id, lane, node, SEED_STEPS, MOTION_STEPS);
    [
        lane(LEAD, name!("Lead"), SAW).into(),
        lane(BASS, name!("Bass"), LOW_VOICE).into(),
        lane(DRUMS, name!("Drums"), KICK).into(),
        launch(LEAD, MOTIF),
        launch(LEAD, MOVING),
        launch(BASS, BASS_NOTES),
        launch(DRUMS, PULSE),
        arrangement::Edit::AddSection(seed).into(),
        arrangement::Edit::AddSection(motion).into(),
        arrangement::Edit::AddInstance(first).into(),
        arrangement::Edit::AddInstance(second).into(),
        item(id!(ItemId(1)), LEAD, MOTIF, 0, SEED_STEPS),
        later(id!(ItemId(2)), LEAD, MOVING),
        later(id!(ItemId(3)), BASS, BASS_NOTES),
        later(id!(ItemId(4)), DRUMS, PULSE),
    ]
}

impl Project {
    /// The built-in sketch: sixteen bars that loop, needing no samples to play.
    pub fn sketch() -> Self {
        let contour = Modulation {
            id: id!(ModulationId(1)),
            name: name!("Music contour"),
            target: Address::Mixer(MixerParam::Strip {
                strip: StripRef::Rack(MUSIC),
                param: StripParam::Gain,
            })
            .into(),
            node: ENERGY,
        };
        let settings = [
            song::Edit::Tempo(136.0).into(),
            song::Edit::End(EndRule::Loop).into(),
            modulation::Edit::Add(contour).into(),
        ];
        let edits = material().into_iter().chain(racks());
        let edits = edits.chain(arranged()).chain(settings);
        let sketch = Self::titled(name!("Material Sketch")).edited(edits);
        sketch.expect("the built-in sketch is a song")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::kind::Kind;
    use cadence_sound::control::{Control, InstrumentParam};
    use cadence_sound::instrument::ModuleParam;

    #[test]
    fn the_built_in_sketch_is_a_whole_song() {
        let sketch = Project::sketch();
        assert_eq!(sketch.song().title.as_str(), "Material Sketch");
        assert_eq!(sketch.parts().steps(), 256);
        assert_eq!(sketch.nodes().len(), 9);
        assert_eq!(sketch.mixer().racks().len(), 5);
        assert_eq!(sketch.arrangement().lanes().len(), 3);
        assert_eq!(sketch.arrangement().items().count(), 4);

        // The lead's notes come round with the harmony they follow, and carry a pan.
        let moving = sketch.nodes().resolve(MOVING).unwrap();
        assert_eq!((moving.kind, moving.period), (Kind::Notes, 320));
        let controls = sketch.parts().note_controls();
        assert_eq!(controls.faults(), []);
        let [(stage, Control::Param(InstrumentParam::Module { param, .. }))] = controls.locks()
        else {
            panic!("the lead locks one control of a module");
        };
        assert_eq!(
            (stage.lane, stage.node, *param),
            (LEAD, MOVING, ModuleParam::Pan)
        );

        // Both sections lie end to end over the whole song, and the lead plays in both.
        let lay = sketch.parts().lay();
        let lead: Vec<_> = lay.lane(LEAD).iter().collect();
        let stretches = lead.iter().map(|shown| (shown.from, shown.until));
        assert_eq!(stretches.collect::<Vec<_>>(), [(0, 64), (64, 256)]);
    }
}
