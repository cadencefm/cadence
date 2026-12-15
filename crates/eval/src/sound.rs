//! The sound a score is played with: the mixer as the song leaves it at rest, and
//! everything that moves as the song goes by.
//!
//! A target that can be somewhere at one step and elsewhere at another is given a lane,
//! with a value for each step of the score. A target only a macro at rest turns is set
//! where the macro has it, once. A strip whose gain a modulation moves keeps its fader
//! and is given a second lane, which scales what the fader lets through.

use crate::driven::{Gain, Moment, Moved};
use crate::memory::Memory;
use crate::song::Uncompiled;
use crate::stream::Hit;
use crate::walk::{Rate, Unread, Walk};
use cadence_dsp::env::{CompiledFilterPattern, MAX_FILTER_ENV_STEPS};
use cadence_id::{NodeId, RackId};
use cadence_model::address::{Address, Target};
use cadence_model::material::kind::{Kind, ValueUnit};
use cadence_music::curve::ValueMode;
use cadence_playback::moving::Moving;
use cadence_playback::sound::{MixerTarget, Sound};
use cadence_sound::control::{InstrumentParam, MarkerRef};
use cadence_sound::instrument::FrameValue;
use cadence_sound::mixer::{LiveFlags, MixerParam, StripRef};

/// How far into a step a hit must fall for a pattern to be made at twice the steps to
/// the bar, with the hit in the second half of its step.
const LATE_HIT: f32 = 0.125;
/// The least a curve must be at for a pattern to trigger there.
const FAINTEST: f32 = 0.005;
/// The hardest a pattern triggers.
const HARDEST: f32 = 127.0;

/// What a pattern triggers at for a share of the hardest: never nothing.
fn level(share: f32) -> u8 {
    (share.clamp(0.0, 1.0) * HARDEST)
        .round()
        .clamp(1.0, HARDEST) as u8
}

/// Something of the sound that can be held away from what is written for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Part {
    Instrument {
        rack: RackId,
        param: InstrumentParam,
    },
    Mixer(MixerParam),
    Marker {
        rack: RackId,
        at: MarkerRef,
    },
}

impl Part {
    /// The part of the sound a target is, when it is one. Nodes, the arrangement, the
    /// song and the macros are read as the song is, and are no part of the sound.
    fn of(target: Target) -> Option<Self> {
        match target {
            Target::Marker { rack, at } => Some(Self::Marker { rack, at }),
            Target::Param(Address::Instrument { rack, param }) => {
                Some(Self::Instrument { rack, param })
            }
            Target::Param(Address::Mixer(param)) => Some(Self::Mixer(param)),
            Target::Param(
                Address::Node { .. }
                | Address::Arrangement(_)
                | Address::Song(_)
                | Address::Macro(_),
            ) => None,
        }
    }

    fn target(self) -> Target {
        match self {
            Self::Instrument { rack, param } => Address::Instrument { rack, param }.into(),
            Self::Mixer(param) => Address::Mixer(param).into(),
            Self::Marker { rack, at } => Target::Marker { rack, at },
        }
    }
}

/// The walks a score is read by: one, or one for each passage of a window. All of them
/// read one mixer, and share one memory: the first's, lent to the walk that reads.
pub(crate) struct Readers<'w, 'a> {
    pub(crate) first: &'w mut Walk<'a>,
    pub(crate) later: &'w mut [Walk<'a>],
    /// The passage whose walk holds the memory.
    lent: usize,
}

impl<'w, 'a> Readers<'w, 'a> {
    /// One walk that reads every step, with its own memory.
    pub(crate) fn one(walk: &'w mut Walk<'a>) -> Self {
        Self {
            first: walk,
            later: &mut [],
            lent: 0,
        }
    }

    /// The walks of a window's passages, the first passage's first, sharing one memory
    /// that remembers no more than `most` for all of them. It is lent to the walk that
    /// reads, and while a walk is not lent the memory it remembers nothing.
    pub(crate) fn sharing(first: &'w mut Walk<'a>, later: &'w mut [Walk<'a>], most: usize) -> Self {
        first.memory = Memory::holding(most);
        for walk in later.iter_mut() {
            walk.memory = Memory::holding(0);
        }
        Self {
            first,
            later,
            lent: 0,
        }
    }

    fn walk(&mut self, passage: usize) -> &mut Walk<'a> {
        let later = passage.checked_sub(1);
        match later.and_then(|later| self.later.get_mut(later)) {
            Some(walk) => walk,
            None => self.first,
        }
    }

    fn all(&self) -> impl Iterator<Item = &Walk<'a>> {
        std::iter::once(&*self.first).chain(self.later.iter())
    }

    fn each(&mut self) -> impl Iterator<Item = &mut Walk<'a>> {
        std::iter::once(&mut *self.first).chain(self.later.iter_mut())
    }

    /// The walk that reads a passage, the first being passage 0, lent the memory. A
    /// passage there is no walk for is read by the first.
    pub(crate) fn of(&mut self, passage: usize) -> &mut Walk<'a> {
        let passage = match passage.checked_sub(1) {
            Some(later) if later < self.later.len() => passage,
            _ => 0,
        };
        if passage != self.lent {
            let lent = self.walk(self.lent);
            let memory = std::mem::replace(&mut lent.memory, Memory::holding(0));
            self.lent = passage;
            let walk = self.walk(passage);
            walk.memory = memory;
            walk.memory.lend(passage);
        }
        self.walk(passage)
    }
}

/// A part of the sound something holds, as a score takes it.
struct Held {
    part: Part,
    /// The strip it is the gain of, where a modulation moves that gain in any passage.
    scaled: Option<StripRef>,
    /// Whether it glides from step to step in any passage.
    mode: ValueMode,
    /// Whether it is somewhere at one step and elsewhere at another.
    moves: bool,
}

impl Held {
    /// The gain a lane of the part carries: the fader alone for a strip that is scaled,
    /// and for anything else what is heard.
    fn gain(&self) -> Gain {
        match self.scaled {
            Some(_) => Gain::Fader,
            None => Gain::Heard,
        }
    }
}

/// The sound of a score of so many steps. `reading` says which passage each step of the
/// score belongs to and the moment of the song it plays; at [`Moment::Still`] nothing
/// that changes with the song is read.
///
/// A part is given a lane when any passage has it somewhere at one step and elsewhere
/// at another, and when two passages have it at rest in different places. Each step of
/// a lane is read by the walk of its passage. The mixer, and what its filters follow,
/// are the first walk's.
pub(crate) fn sound<'a>(
    readers: &mut Readers<'_, 'a>,
    flags: &LiveFlags,
    steps: usize,
    reading: impl Fn(usize) -> (usize, Moment),
) -> Result<Sound, Uncompiled> {
    let source = readers.first.parts.mixer;
    let grooves = readers.first.grooves;
    let mut parts: Vec<Part> = Vec::new();
    for part in readers.all().flat_map(|walk| walk.held_sound()) {
        if !parts.contains(&part) {
            parts.push(part);
        }
    }

    // What nothing moves is set once, where a macro at rest has it, before the
    // instruments are compiled.
    let mut mixer = source.clone();
    let mut markers_at_rest = Vec::new();
    let mut held: Vec<Held> = Vec::new();
    for part in parts {
        let target = part.target();
        let scaled = readers.all().find_map(|walk| walk.scaled(target));
        let mut mode = ValueMode::Hold;
        for walk in readers.each() {
            if walk.lane_mode(target)? == ValueMode::Ramp {
                mode = ValueMode::Ramp;
            }
        }
        let mut part = Held {
            part,
            scaled,
            mode,
            moves: false,
        };
        let gain = part.gain();
        let rests = readers
            .each()
            .map(|walk| walk.moved(target, Moment::Still, Gain::Fader, 0));
        let rests: Vec<Option<Moved>> = rests.collect::<Result<_, _>>()?;
        let moved = readers.all().any(|walk| walk.moves(target, gain));
        part.moves = moved || rests.windows(2).any(|pair| pair[0] != pair[1]);
        if let (false, Some(Some(Moved::Position(along)))) = (part.moves, rests.first()) {
            match part.part {
                Part::Instrument { rack, param } => {
                    if let Some(instrument) = mixer.instrument_mut(rack) {
                        instrument.set_position(param, *along);
                    }
                }
                Part::Mixer(param) => mixer.set_position(param, *along),
                // A marker is measured against its sample, which only who plays it has.
                Part::Marker { rack, at } => markers_at_rest.push((rack, at, *along)),
            }
        }
        held.push(part);
    }

    let lane = |id| {
        let has = |walk: &Walk<'a>| walk.parts.arrangement.lane(id).is_some();
        readers.all().any(has)
    };
    let flags = flags.only(lane, |id| source.rack(id).is_some());
    let follow = |node| readers.first.pattern(node);
    let mut sound = Sound::new(mixer, flags, grooves.patterns(), steps, follow)?;
    let read: Vec<(usize, Moment)> = (0..steps).map(reading).collect();

    for part in &held {
        let Some(strip) = part.scaled else {
            continue;
        };
        let scale = read.iter().map(|&(passage, moment)| {
            let walk = readers.of(passage);
            walk.gain_scale(strip, moment)
        });
        let scale: Vec<f32> = scale.collect::<Result<_, _>>()?;
        if let Some(moving) = Moving::new(part.mode, scale) {
            sound.drive_mixer(MixerTarget::GainScale(strip), moving)?;
        }
    }

    for part in held.iter().filter(|part| part.moves) {
        let (mode, gain) = (part.mode, part.gain());
        let parts = readers.first.parts;
        // A part held is one the mixer has, and so one with a specification.
        let mut along = |address: Address| {
            let Some(spec) = parts.spec(address, grooves) else {
                return Ok(None);
            };
            let along = read
                .iter()
                .map(|&(passage, moment)| readers.of(passage).along(address, &spec, moment, gain));
            let along: Vec<f32> = along.collect::<Result<_, _>>()?;
            Ok::<_, Unread>(Moving::new(mode, along))
        };
        match part.part {
            Part::Instrument { rack, param } => {
                if let Some(moving) = along(Address::Instrument { rack, param })? {
                    sound.drive(rack, param, moving)?;
                }
            }
            Part::Mixer(param) => {
                if let Some(moving) = along(Address::Mixer(param))? {
                    sound.drive_mixer(param, moving)?;
                }
            }
            Part::Marker { rack, at } => {
                let target = part.part.target();
                let frames = read.iter().map(|&(passage, moment)| {
                    let walk = readers.of(passage);
                    walk.marker(target, moment)
                });
                let frames: Vec<FrameValue> = frames.collect::<Result<_, _>>()?;
                if let Some(moving) = Moving::new(mode, frames) {
                    sound.drive_marker(rack, at, moving)?;
                }
            }
        }
    }

    for (rack, at, along) in markers_at_rest {
        let frames = std::iter::repeat_n(FrameValue::Normalized(along), steps);
        if let Some(moving) = Moving::new(ValueMode::Hold, frames) {
            sound.drive_marker(rack, at, moving)?;
        }
    }

    Ok(sound)
}

impl<'a> Walk<'a> {
    /// Every part of the sound that something in the project or a hand can hold away
    /// from what is written for it, each once. What cannot be driven, in the mixer
    /// the walk reads, is held by nothing: a hand on it, or a later passage of a window
    /// moving what the window's mixer lacks.
    pub(crate) fn held_sound(&self) -> Vec<Part> {
        let parts = self.parts;
        let driven = parts.driven().map(|(_, target)| target);
        let hands = self.held.iter().map(|(target, _)| *target);
        let drivable = driven
            .chain(hands)
            .filter(|target| parts.drivable(*target).is_ok());
        let mut held: Vec<Part> = Vec::new();
        for part in drivable.filter_map(Part::of) {
            if !held.contains(&part) {
                held.push(part);
            }
        }
        held
    }

    /// Whether what moves a target moves it smoothly from step to step: the curve of
    /// its modulation, or of the modulation of the macro that turns it.
    fn lane_mode(&mut self, target: Target) -> Result<ValueMode, Unread> {
        let modulations = self.parts.modulations;
        let own = modulations.moving(target);
        let moving = own.or_else(|| {
            let slot = self.parts.macros.turning(target)?;
            modulations.moving(Target::Param(Address::Macro(slot)))
        });
        let place = self.alone().place;
        match moving {
            Some(held) => self.mode(held.node, &place),
            None => Ok(ValueMode::Hold),
        }
    }

    /// The pattern a filter is triggered by when it follows a node, over one round of
    /// the node read for itself. Nothing for a node that cannot be followed.
    ///
    /// A curve triggers wherever it is above nothing, as hard as it is high, with a
    /// step of the pattern for each step of what the curve is made from: one stretched
    /// to twice or half its pace is a pattern of thirty-two or eight steps to the bar.
    /// Notes and rhythms trigger where they are struck, as hard as they are struck, and
    /// a hit well into its step makes the pattern one of thirty-two steps to the bar.
    /// A curve of degrees triggers nothing, and is refused.
    pub(crate) fn pattern(&mut self, node: NodeId) -> Result<CompiledFilterPattern, Unread> {
        let seat = self.alone();
        let resolved = self.resolved(node, &seat.place)?;
        let most = MAX_FILTER_ENV_STEPS;
        let period = resolved.period.clamp(1, most as u64) as usize;
        let mut steps = [0_u8; MAX_FILTER_ENV_STEPS];
        let pattern = |resolution, length: usize, smooth_attack, steps| CompiledFilterPattern {
            resolution,
            length: length.clamp(1, most) as u8,
            smooth_attack,
            steps,
        };
        match resolved.kind {
            Kind::Values(ValueUnit::Degrees) => Err(Unread::Kind(node)),
            Kind::Values(ValueUnit::Normalized) => {
                let (num, den) = match self.rate(node, &seat.place, 0)? {
                    Some(Rate::DOUBLE) => (2, 1),
                    Some(Rate::HALF) => (1, 2),
                    _ => (1, 1),
                };
                let resolution = (16 * num / den) as u8;
                let length = (resolved.period.saturating_mul(num) / den).clamp(1, most as u64);
                let length = length as usize;
                for (slot, step) in steps[..length].iter_mut().enumerate() {
                    let time = (slot as u64 * den) as f64 / num as f64;
                    let share = self.curve(node, time, &seat)?;
                    if share > FAINTEST {
                        *step = level(share);
                    }
                }
                let smooth = self.mode(node, &seat.place)? == ValueMode::Ramp;
                Ok(pattern(resolution, length, smooth, steps))
            }
            Kind::Notes | Kind::Rhythm => {
                let hits = (0..period).map(|step| self.hits(node, step as i64, &seat));
                let hits: Vec<_> = hits.collect::<Result<_, _>>()?;
                let late = |hit: &Hit| hit.offset.get() >= LATE_HIT;
                let halved = hits.iter().flatten().any(late) && period <= most / 2;
                let length = if halved { period * 2 } else { period };
                for (step, hits) in hits.iter().enumerate() {
                    for hit in hits.iter().filter(|hit| hit.level.as_f32() > 0.0) {
                        let slot = match halved {
                            true => step * 2 + usize::from(late(hit)),
                            false => step,
                        };
                        let slot = &mut steps[slot.min(length - 1)];
                        *slot = (*slot).max(level(hit.level.as_f32()));
                    }
                }
                let resolution = if halved { 32 } else { 16 };
                Ok(pattern(resolution, length, false, steps))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{
        at, band, band_on, curve, degree, n, node, notes, rhythm, song, stage, RACK,
    };
    use crate::memory::MOST_HELD;
    use cadence_id::{id, ModulationId, ZoneId};
    use cadence_model::arrangement::section::Setting;
    use cadence_model::macros::{Binding, Edit as Turn, Macro, MacroSlot};
    use cadence_model::material::kind::ValueUnit;
    use cadence_model::material::transform::{NodeParam, Transform};
    use cadence_model::modulation::{Edit as Modulate, Modulation};
    use cadence_model::project::{Edit, Project};
    use cadence_music::curve::ValueMode;
    use cadence_music::note::{Note, Tone, Velocity};
    use cadence_notation::name;
    use cadence_sound::control::InstrumentParam;
    use cadence_sound::filter_grooves::GrooveBank;
    use cadence_sound::instrument::{Instrument, RackParam, SampleMarker};
    use cadence_sound::mixer::{self, Rack};
    use cadence_sound::mixer::{StripParam, StripRef};

    const STEPS: usize = 8;

    fn on_rack(param: RackParam) -> Address {
        Address::Instrument {
            rack: RACK,
            param: InstrumentParam::Rack { param },
        }
    }

    const MASTER_GAIN: MixerParam = MixerParam::Strip {
        strip: StripRef::Master,
        param: StripParam::Gain,
    };

    fn moving(number: u64, target: Target, node: u64) -> Edit {
        let id = ModulationId::new(number).unwrap();
        let (name, node) = (name!("Moving"), n(node));
        Edit::Modulations(Modulate::Add(Modulation {
            id,
            name,
            target,
            node,
        }))
    }

    /// A band with a curve that rises over four steps and one that holds at half.
    fn curved() -> Project {
        let rising = [(0, 0.0), (4, 1.0)];
        band([
            (1, curve(ValueUnit::Normalized, ValueMode::Ramp, 8, &rising)),
            (
                2,
                curve(ValueUnit::Normalized, ValueMode::Hold, 4, &[(0, 0.5)]),
            ),
        ])
    }

    /// The sound of a score that plays the song from its first step.
    fn flagged(project: &Project, held: &[(Target, f32)], flags: &LiveFlags) -> Sound {
        let grooves = GrooveBank::empty();
        let mut walk = Walk::holding(project.parts(), &grooves, held);
        let every = |slot| (0, Moment::Step(slot as u64));
        let sound = super::sound(&mut Readers::one(&mut walk), flags, STEPS, every);
        sound.expect("the sound compiles")
    }

    fn sound(project: &Project, held: &[(Target, f32)]) -> Sound {
        flagged(project, held, &LiveFlags::default())
    }

    #[test]
    fn walks_that_share_a_memory_remember_only_while_it_is_lent_to_them() {
        // A shift reads how far it shifts as a setting, which a walk remembers.
        let ramp = curve(ValueUnit::Normalized, ValueMode::Ramp, 4, &[(0, 0.0)]);
        let project = song([(1, ramp), (2, stage(Transform::Shift { steps: 1 }, 1, &[]))]);
        let grooves = GrooveBank::empty();
        let walk = || Walk::new(project.parts(), &grooves);
        let (mut first, mut later) = (walk(), vec![walk(), walk()]);
        let mut readers = Readers::sharing(&mut first, &mut later, MOST_HELD);
        let shift = |walk: &mut Walk<'_>| {
            let seat = walk.alone();
            walk.setting(n(2), NodeParam::ShiftSteps, &seat, 0)
        };
        for walk in readers.each() {
            assert_eq!(shift(walk), Ok(1.0));
        }
        let held = |readers: &Readers<'_, '_>| -> Vec<usize> {
            readers.all().map(|walk| walk.memory.held()).collect()
        };
        assert_eq!(held(&readers), [2, 0, 0]);
        // Lent to the last, the memory goes with it, and keeps what the last reads
        // apart from what the first did.
        assert_eq!(shift(readers.of(2)), Ok(1.0));
        assert_eq!(held(&readers), [0, 0, 4]);
    }

    #[test]
    fn what_moves_is_given_a_lane_and_what_a_macro_at_rest_turns_is_set_once() {
        let slot = MacroSlot::new(1).unwrap();
        let (cutoff, pan) = (on_rack(RackParam::Cutoff), on_rack(RackParam::Pan));
        let turned = [
            Turn::Add {
                slot,
                held: Macro::new(name!("Width")),
            },
            Turn::Bind {
                slot,
                binding: Binding::new(pan.into(), 0.0, 1.0).unwrap(),
            },
            Turn::Turn { slot, value: 0.75 },
        ];
        let project = curved().edited([moving(1, cutoff.into(), 1)]).unwrap();
        let project = project.edited(turned.map(Edit::Macros)).unwrap();
        let compiled = sound(&project, &[]);

        let [lane] = compiled.params() else {
            panic!("one lane, for the cutoff");
        };
        let rack = RackParam::Cutoff;
        assert_eq!(lane.at.control, InstrumentParam::Rack { param: rack });
        assert_eq!(lane.moving.mode(), ValueMode::Ramp);
        assert_eq!(lane.moving.values()[..5], [0.0, 0.25, 0.5, 0.75, 1.0]);
        // Three quarters of the way round its dial, a pan is halfway to the right.
        let at_rest = compiled.mixer().instrument(RACK).unwrap();
        let pan_at = InstrumentParam::Rack {
            param: RackParam::Pan,
        };
        assert_eq!(at_rest.param(pan_at), Some(0.5));

        // A macro that is itself moved moves what it turns.
        let dial = Target::Param(Address::Macro(slot));
        let swept = project.edited([moving(2, dial, 1)]).unwrap();
        let compiled = sound(&swept, &[]);
        let turned = compiled
            .params()
            .iter()
            .find(|lane| lane.at.control == pan_at);
        let turned = turned.expect("a lane for the pan");
        assert_eq!(turned.moving.values()[..5], [0.0, 0.25, 0.5, 0.75, 1.0]);
    }

    #[test]
    fn a_strip_whose_gain_is_modulated_is_scaled_and_keeps_its_fader() {
        let project = curved().edited([moving(1, Target::Param(MASTER_GAIN.into()), 2)]);
        let project = project.unwrap();
        let compiled = sound(&project, &[]);
        let [lane] = compiled.mixed() else {
            panic!("one lane, scaling the master");
        };
        assert_eq!(lane.at, MixerTarget::GainScale(StripRef::Master));
        assert_eq!(lane.moving.values(), [0.5; STEPS]);

        // A section that pins the fader moves the fader, and the scale stays.
        let pin = Setting::Pin {
            address: MASTER_GAIN.into(),
            value: Some(0.25),
        };
        let pinned = [
            crate::fixture::section(1, 4),
            crate::fixture::instance(1, 1, 4),
            crate::fixture::in_section(1, pin),
        ];
        let written = project.parts().written(MASTER_GAIN.into()).unwrap();
        let project = project.edited(pinned).unwrap();
        let compiled = sound(&project, &[]);
        let fader = compiled.moving(MASTER_GAIN).expect("a lane for the fader");
        let along = |value| StripParam::Gain.spec().normalize(value);
        assert_eq!(fader.values()[3..5], [along(written), along(0.25)]);
        let scale = compiled.moving(MixerTarget::GainScale(StripRef::Master));
        assert_eq!(scale.map(Moving::values), Some(&[0.5; STEPS][..]));
    }

    #[test]
    fn a_hand_on_a_strip_gain_a_modulation_moves_is_the_scale_at_every_step() {
        let strip = StripRef::Rack(RACK);
        let gain = Target::Param(Address::Mixer(MixerParam::Strip {
            strip,
            param: StripParam::Gain,
        }));
        let project = curved().edited([moving(1, gain, 1)]).unwrap();
        let scaled = |held: &[(Target, f32)]| {
            let compiled = sound(&project, held);
            // The fader is where it was written, and is given no lane.
            assert_eq!(compiled.mixed().len(), 1);
            let scale = compiled.moving(MixerTarget::GainScale(strip));
            scale.expect("a lane scaling the strip").values().to_vec()
        };
        // The curve rises over four steps and falls back over the next four.
        assert_eq!(scaled(&[]), [0.0, 0.25, 0.5, 0.75, 1.0, 0.75, 0.5, 0.25]);
        assert_eq!(scaled(&[(gain, 0.25)]), [0.25; STEPS]);
    }

    #[test]
    fn a_curve_made_of_a_ramp_by_stages_moves_as_the_ramp_does() {
        let cutoff = on_rack(RackParam::Cutoff);
        let later = node(3, stage(Transform::Shift { steps: 4 }, 1, &[]));
        let backwards = node(4, stage(Transform::Reverse, 3, &[]));
        let edits = [later, backwards, moving(1, cutoff.into(), 4)];
        let project = curved().edited(edits).unwrap();
        let compiled = sound(&project, &[]);
        let [lane] = compiled.params() else {
            panic!("one lane, for the cutoff");
        };
        assert_eq!(lane.moving.mode(), ValueMode::Ramp);
        // Four steps on, the ramp falls and then rises; backwards from its last step
        // it does the same a step sooner.
        let values = [0.75, 0.5, 0.25, 0.0, 0.25, 0.5, 0.75, 1.0];
        assert_eq!(lane.moving.values(), values);
        // A filter that follows it opens smoothly, as it does for the ramp itself.
        let (resolution, steps, smooth) = followed(&project, 4);
        assert_eq!((resolution, smooth), (16, true));
        assert_eq!(steps, [95, 64, 32, 0, 32, 64, 95, 127]);
        assert!(followed(&project, 1).2);
    }

    #[test]
    fn a_macro_at_rest_on_the_amount_of_a_cable_is_written_into_the_compiled_cable() {
        // The cable from the filter envelope to the filter's cutoff, which is written
        // at nothing and reaches six octaves either way.
        let cable = id!(CableId(5));
        let amount = InstrumentParam::Cable {
            zone: ZoneId::FIRST,
            cable,
        };
        let address = Address::Instrument {
            rack: RACK,
            param: amount,
        };
        let slot = MacroSlot::new(1).unwrap();
        let turned = [
            Turn::Add {
                slot,
                held: Macro::new(name!("Sweep")),
            },
            Turn::Bind {
                slot,
                binding: Binding::new(address.into(), 0.5, 1.0).unwrap(),
            },
            Turn::Turn { slot, value: 0.75 },
        ];
        let written = band_on(Instrument::default_synth(), []);
        let turned = written.edited(turned.map(Edit::Macros)).unwrap();
        let wired = |project: &Project| {
            let compiled = sound(project, &[]);
            assert_eq!(compiled.params(), []);
            let at_rest = compiled.mixer().instrument(RACK).unwrap();
            let graph = at_rest.zone(ZoneId::FIRST).expect("its one zone").graph();
            let index = graph
                .compiled()
                .cable_index_for_id(cable)
                .expect("the cable");
            (
                at_rest.param(amount),
                graph.compiled().cables()[index].amount,
            )
        };
        assert_eq!(wired(&written), (Some(0.0), 0.0));
        // Three quarters turned, the macro has the dial seven eighths along: four and
        // a half octaves up.
        assert_eq!(wired(&turned), (Some(4.5), 4.5));
    }

    #[test]
    fn a_hand_holds_a_parameter_for_every_step_and_one_on_nothing_is_left_out() {
        let cutoff = on_rack(RackParam::Cutoff);
        let nowhere = Address::Instrument {
            rack: id!(RackId(9)),
            param: InstrumentParam::Rack {
                param: RackParam::Cutoff,
            },
        };
        let held = [(cutoff.into(), 0.3), (nowhere.into(), 0.9)];
        let compiled = sound(&curved(), &held);
        let [lane] = compiled.params() else {
            panic!("one lane, for the cutoff that is held");
        };
        assert_eq!(lane.moving.values(), [0.3; STEPS]);
    }

    #[test]
    fn a_marker_is_left_along_its_dial_for_whoever_has_the_sample() {
        let sampler = Rack::playing(RACK, name!("Chop"), Instrument::default_sampler());
        let half = curve(ValueUnit::Normalized, ValueMode::Hold, 4, &[(0, 0.5)]);
        let project = song([(1, half)])
            .edited([mixer::Edit::AddRack(sampler).into()])
            .unwrap();
        let instrument = project.parts().mixer.instrument(RACK).unwrap();
        let (zone, _, module, _) = instrument.samplers().next().unwrap();
        let at = MarkerRef {
            zone,
            module,
            marker: SampleMarker::Start,
        };
        let start = Target::Marker { rack: RACK, at };
        let frames = |project: &Project| {
            let compiled = sound(project, &[]);
            let [lane] = compiled.marker_lanes() else {
                panic!("one lane, for the start of the sample");
            };
            assert_eq!(lane.at.control, at);
            lane.moving.values().to_vec()
        };

        let slot = MacroSlot::new(1).unwrap();
        let turned = [
            Turn::Add {
                slot,
                held: Macro::new(name!("Chop")),
            },
            Turn::Bind {
                slot,
                binding: Binding::new(start, 0.0, 1.0).unwrap(),
            },
            Turn::Turn { slot, value: 0.25 },
        ];
        let at_rest = project.edited(turned.map(Edit::Macros)).unwrap();
        assert_eq!(frames(&at_rest), [FrameValue::Normalized(0.25); STEPS]);
        assert_eq!(sound(&project, &[]).marker_lanes(), []);

        let moved = project.edited([moving(1, start, 1)]).unwrap();
        assert_eq!(frames(&moved), [FrameValue::Normalized(0.5); STEPS]);
    }

    fn followed(project: &Project, node: u64) -> (u8, Vec<u8>, bool) {
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let pattern = walk
            .pattern(n(node))
            .expect("something a filter can follow");
        let steps = pattern.steps[..usize::from(pattern.length)].to_vec();
        (pattern.resolution, steps, pattern.smooth_attack)
    }

    fn struck(velocity: f32) -> Note {
        Note::new(Tone {
            velocity: Velocity::clamped(velocity),
            ..degree(1).tones.lead()
        })
    }

    #[test]
    fn a_filter_follows_hits_a_sixteenth_each_and_as_hard_as_they_are_struck() {
        let nodes = [
            (1, rhythm("x..x")),
            (2, notes(4, &[(0, struck(0.5)), (2, struck(1.0))])),
        ];
        let project = band(nodes);
        assert_eq!(followed(&project, 1), (16, vec![127, 0, 0, 127], false));
        assert_eq!(followed(&project, 2), (16, vec![64, 0, 127, 0], false));
    }

    #[test]
    fn a_hit_well_into_its_step_has_a_filter_follow_at_twice_the_steps() {
        let late = (1, notes(2, &[(0, struck(1.0)), (1, at(struck(0.5), 0.5))]));
        let project = band([late]);
        assert_eq!(followed(&project, 1), (32, vec![127, 0, 0, 64], false));
    }

    #[test]
    fn a_filter_follows_a_curve_a_step_for_each_step_of_what_it_is_made_from() {
        let gate = [(0, 1.0), (2, 0.0)];
        let nodes = [
            (1, curve(ValueUnit::Normalized, ValueMode::Hold, 4, &gate)),
            (2, stage(Transform::TimeScale { num: 2, den: 1 }, 1, &[])),
            (3, stage(Transform::TimeScale { num: 1, den: 2 }, 1, &[])),
            (4, curve(ValueUnit::Normalized, ValueMode::Ramp, 4, &gate)),
            (5, curve(ValueUnit::Degrees, ValueMode::Hold, 4, &gate)),
        ];
        let project = band(nodes);
        assert_eq!(followed(&project, 1), (16, vec![127, 127, 0, 0], false));
        assert_eq!(followed(&project, 2), (32, vec![127, 127, 0, 0], false));
        assert_eq!(followed(&project, 3), (8, vec![127, 127, 0, 0], false));
        assert!(followed(&project, 4).2);

        // Degrees are not a share of anything.
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        assert_eq!(walk.pattern(n(5)), Err(Unread::Kind(n(5))));
    }

    #[test]
    fn stretches_one_after_another_are_followed_as_what_they_come_to() {
        // Sixteen stretches that each change nothing, sixteen steps over sixteen, and
        // then one that doubles.
        let gate = [(0, 1.0), (2, 0.0)];
        let mut nodes = vec![(1, curve(ValueUnit::Normalized, ValueMode::Hold, 4, &gate))];
        let same = Transform::TimeScale { num: 16, den: 16 };
        nodes.extend((2..18).map(|id| (id, stage(same.clone(), id - 1, &[]))));
        nodes.push((18, stage(Transform::TimeScale { num: 2, den: 1 }, 17, &[])));
        // And as many that each pass sixteen steps in one, which no filter follows.
        let fast = Transform::TimeScale { num: 16, den: 1 };
        nodes.extend((19..31).map(|id| (id, stage(fast.clone(), id - 1, &[]))));
        let project = band(nodes);
        assert_eq!(followed(&project, 17).0, 16);
        assert_eq!(followed(&project, 18).0, 32);
        assert_eq!(followed(&project, 30).0, 16);
    }

    #[test]
    fn the_flags_of_what_is_gone_are_left_behind() {
        let mut flags = LiveFlags::default();
        flags.muted_racks.extend([RACK, id!(RackId(9))]);
        let compiled = flagged(&curved(), &[], &flags);
        assert_eq!(
            compiled.flags().muted_racks.iter().collect::<Vec<_>>(),
            [&RACK]
        );
    }
    #[test]
    fn a_pattern_that_cannot_be_read_is_refused() {
        // Each stack plays the rhythm before it twice: the tenth strikes 512 times.
        let mut nodes = vec![(1, rhythm("x..."))];
        for node in 2..=10 {
            nodes.push((node, stage(Transform::Stack, node - 1, &[node - 1])));
        }
        let project = song(nodes);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        assert!(walk.pattern(n(9)).is_ok());
        assert_eq!(walk.pattern(n(10)), Err(Unread::Crowded(n(10))));
    }
}
