//! What a parameter is at a moment of the song.
//!
//! Four things can hold a parameter away from what is written for it, and the nearest
//! to the player wins: a hand on it, a modulation moving it, a section or an instance
//! pinning it, and a macro turning it. That order is stated here once, and everything
//! that needs a parameter's value while the song plays asks here.

use crate::walk::{Place, Seat, Walk, Whose};
use cadence_dsp::gain::MAX_CHANNEL_GAIN;
use cadence_model::address::{Address, Target};
use cadence_model::material::nodes::MAX_DEPTH;
use cadence_sound::instrument::FrameValue;
use cadence_sound::mixer::{MixerParam, StripParam, StripRef};

/// When a parameter is read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Moment {
    /// At no step of the song: nothing that changes with the song is read.
    Still,
    /// At the start of a song step.
    Step(u64),
    /// At a time within the song, counted in steps.
    Time(f64),
}

impl From<Option<u64>> for Moment {
    fn from(step: Option<u64>) -> Self {
        step.map_or(Self::Still, Self::Step)
    }
}

impl Moment {
    /// The song step it falls in.
    fn step(self) -> Option<u64> {
        match self {
            Self::Still => None,
            Self::Step(step) => Some(step),
            Self::Time(time) => (time.is_finite() && time >= 0.0).then(|| time.floor() as u64),
        }
    }

    /// The time a modulation is read at.
    fn time(self) -> Option<f64> {
        match self {
            Self::Still => None,
            Self::Step(step) => Some(step as f64),
            Self::Time(time) => self.step().map(|_| time),
        }
    }
}

/// Where something holds a parameter: along its dial from nothing to one, or at a value
/// of its own measure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Moved {
    Position(f32),
    Value(f32),
}

/// Which of a strip's two gains is read while a modulation moves the strip's gain. A
/// modulation does not replace the fader there: it scales what the fader lets through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gain {
    /// What is heard: the fader, scaled.
    Heard,
    /// The fader alone.
    Fader,
}

fn strip_gain(target: Target) -> Option<StripRef> {
    match target {
        Target::Param(Address::Mixer(MixerParam::Strip {
            strip,
            param: StripParam::Gain,
        })) => Some(strip),
        _ => None,
    }
}

impl<'a> Walk<'a> {
    /// Where a hand holds a target.
    fn hand(&self, target: Target) -> Option<f32> {
        let held = self.held.iter().rev();
        let mut said = held.filter(|(held, along)| *held == target && along.is_finite());
        said.next().map(|(_, along)| along.clamp(0.0, 1.0))
    }

    /// Where a modulation has a target at a moment.
    fn modulated(&mut self, target: Target, moment: Moment, depth: usize) -> Option<f32> {
        let time = moment.time()?;
        let curve = self.parts.modulations.moving(target)?.node;
        let seat = self.seat(Whose::Song, moment.step()?)?;
        let along: f32 = self.read(curve, time, &seat, depth + 1).ok()?;
        along.is_finite().then(|| along.clamp(0.0, 1.0))
    }

    /// The value the section or instance a moment falls in pins a parameter at.
    fn pinned(&self, target: Target, moment: Moment) -> Option<f32> {
        let Target::Param(address) = target else {
            return None;
        };
        self.parts.scope_at(moment.step()?).pinned(address)
    }

    /// Where the macro that turns a target has it at a moment.
    fn turned(&mut self, target: Target, moment: Moment, depth: usize) -> Option<f32> {
        let slot = self.parts.macros.turning(target)?;
        let held = self.parts.macros.get(slot)?;
        let binding = held.binding(target)?;
        let dial = Target::Param(Address::Macro(slot));
        let turned = match self.moved(dial, moment, Gain::Heard, depth + 1) {
            Some(Moved::Position(along) | Moved::Value(along)) => along,
            None => held.value(),
        };
        Some(binding.at(turned))
    }

    /// What holds a target away from what is written for it at a moment: nothing when
    /// only what is written does.
    pub(crate) fn moved(
        &mut self,
        target: Target,
        moment: Moment,
        gain: Gain,
        depth: usize,
    ) -> Option<Moved> {
        if depth >= MAX_DEPTH {
            return None;
        }
        if let Some(strip) = self.scaled(target) {
            return self.strip_gain(strip, target, moment, gain, depth);
        }
        if let Some(along) = self.hand(target) {
            return Some(Moved::Position(along));
        }
        if let Some(along) = self.modulated(target, moment, depth) {
            return Some(Moved::Position(along));
        }
        if let Some(value) = self.pinned(target, moment) {
            return Some(Moved::Value(value));
        }
        self.turned(target, moment, depth).map(Moved::Position)
    }

    /// The strip a target is the gain of, where a modulation moves that gain. Such a
    /// strip keeps its fader where it is, and what moves its gain scales what the fader
    /// lets through.
    pub(crate) fn scaled(&self, target: Target) -> Option<StripRef> {
        let moved = self.parts.modulations.moving(target).is_some();
        strip_gain(target).filter(|_| moved)
    }

    /// How much of what a fader lets through a hand or a modulation leaves.
    fn scale(&mut self, target: Target, moment: Moment, depth: usize) -> Option<f32> {
        match self.hand(target) {
            Some(scale) => Some(scale),
            None => self.modulated(target, moment, depth),
        }
    }

    /// How much of what a strip's fader lets through is heard at a moment, where a
    /// modulation moves the strip's gain: all of it when nothing holds it then.
    pub(crate) fn gain_scale(&mut self, strip: StripRef, moment: Moment) -> f32 {
        let gain = MixerParam::Strip {
            strip,
            param: StripParam::Gain,
        };
        let scale = self.scale(Target::Param(gain.into()), moment, 0);
        scale.unwrap_or(1.0)
    }

    /// Whether a target can be somewhere at one step of the song and elsewhere at
    /// another: a hand holds it, a modulation moves it, a section or an instance pins
    /// it, or the macro that turns it is itself moved. For the fader of a strip whose
    /// gain a modulation moves, the hand and the modulation do not count: they scale
    /// what the fader lets through.
    pub(crate) fn moves(&self, target: Target, gain: Gain, depth: usize) -> bool {
        if depth >= MAX_DEPTH {
            return false;
        }
        let modulated = self.parts.modulations.moving(target).is_some();
        let scaled = gain == Gain::Fader && self.scaled(target).is_some();
        if !scaled && (modulated || self.hand(target).is_some()) {
            return true;
        }
        let mut settings = self.parts.arrangement.settings();
        let pinned = match target {
            Target::Param(address) => settings.any(|(_, set)| set.pins.get(address).is_some()),
            Target::Marker { .. } => false,
        };
        let turning = self.parts.macros.turning(target);
        pinned
            || turning.is_some_and(|slot| {
                let dial = Target::Param(Address::Macro(slot));
                self.moves(dial, Gain::Heard, depth + 1)
            })
    }

    /// The gain of a strip a modulation moves: the fader where a pin, a macro or what is
    /// written has it, and for what is heard, that scaled by the hand or the modulation.
    fn strip_gain(
        &mut self,
        strip: StripRef,
        target: Target,
        moment: Moment,
        gain: Gain,
        depth: usize,
    ) -> Option<Moved> {
        let within = |gain: f32| gain.clamp(0.0, MAX_CHANNEL_GAIN);
        let pinned = self
            .pinned(target, moment)
            .map(|gain| Moved::Value(within(gain)));
        let fader = match pinned {
            Some(pinned) => Some(pinned),
            None => self.turned(target, moment, depth).map(Moved::Position),
        };
        if gain == Gain::Fader {
            return fader;
        }
        let scale = self.scale(target, moment, depth);
        if scale.is_none() && fader.is_none() {
            return None;
        }
        let spec = StripParam::Gain.spec();
        let fader = match fader {
            Some(Moved::Value(gain)) => gain,
            Some(Moved::Position(along)) => spec.denormalize(along),
            None => within(self.parts.mixer.strip(strip)?.gain()),
        };
        Some(Moved::Value(within(fader * scale.unwrap_or(1.0))))
    }

    /// The value of a parameter at a moment, in its own measure: where something holds
    /// it, or what is written. Nothing when it is unset and nothing holds it, and
    /// nothing when it is not there.
    pub fn value(&mut self, address: Address, moment: Moment) -> Option<f32> {
        let driven = self.driven(address, moment);
        driven.or_else(|| self.parts.written(address))
    }

    /// The value something holds a parameter at at a moment, in its own measure:
    /// nothing when only what is written says what it is.
    pub(crate) fn driven(&mut self, address: Address, moment: Moment) -> Option<f32> {
        match self.moved(Target::Param(address), moment, Gain::Heard, 0)? {
            Moved::Value(value) => Some(value),
            Moved::Position(along) => {
                let spec = self.parts.spec(address, self.grooves)?;
                Some(spec.denormalize(along))
            }
        }
    }

    /// Where along its dial a parameter is at a moment: where something holds it, or
    /// where what is written puts it.
    pub fn position(&mut self, address: Address, moment: Moment, gain: Gain) -> Option<f32> {
        let spec = self.parts.spec(address, self.grooves)?;
        let along = match self.moved(Target::Param(address), moment, gain, 0) {
            Some(Moved::Position(along)) => along,
            Some(Moved::Value(value)) => spec.normalize(value),
            None => spec.normalize(self.parts.written(address)?),
        };
        Some(along.clamp(0.0, 1.0))
    }

    /// Where a marker of a sampler is at a moment. A marker is measured against a
    /// sample the project only names, so what holds it is left along its dial for
    /// whoever has the sample.
    pub fn marker(&mut self, target: Target, moment: Moment) -> FrameValue {
        match self.moved(target, moment, Gain::Heard, 0) {
            Some(Moved::Position(along)) => FrameValue::Normalized(along.clamp(0.0, 1.0)),
            Some(Moved::Value(frame)) => FrameValue::Native(frame.max(0.0).round() as usize),
            None => FrameValue::Written,
        }
    }

    /// The seat everything sounding at a song step is read in.
    pub fn song_seat(&mut self, song_step: u64) -> Seat<'a> {
        let seat = self.seat(Whose::Song, song_step);
        seat.unwrap_or_else(|| self.alone())
    }

    /// The place everything sounding at a song step is read in.
    pub fn song_place(&mut self, song_step: u64) -> Place<'a> {
        self.song_seat(song_step).place
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{curve, degree, n, node, notes, song, stage};
    use cadence_id::id;
    use cadence_model::arrangement::section::{Instance, Section, Setting, SettingsRef};
    use cadence_model::arrangement::Edit as Arrange;
    use cadence_model::macros::{Binding, Edit as Turn, Macro, MacroSlot};
    use cadence_model::material::kind::ValueUnit;
    use cadence_model::material::transform::{NodeParam, Transform};
    use cadence_model::modulation::{Edit as Modulate, Modulation};
    use cadence_model::project::{Edit, Project};
    use cadence_music::curve::ValueMode;
    use cadence_notation::name;
    use cadence_sound::filter_grooves::GrooveBank;

    /// A transposition that is written at nothing, and reaches from 96 semitones down
    /// to 96 up along its dial.
    const TRANSPOSE: Address = Address::Node {
        node: id!(NodeId(2)),
        param: NodeParam::Transpose,
    };

    fn base() -> Project {
        let nodes = [
            (1, notes(1, &[(0, degree(1))])),
            (2, stage(Transform::Transpose { semitones: 0 }, 1, &[])),
        ];
        song(nodes)
    }

    fn turned(project: &Project) -> Project {
        let slot = MacroSlot::new(1).unwrap();
        let binding = Binding::new(TRANSPOSE.into(), 0.5, 1.0).unwrap();
        let edits = [
            Turn::Add {
                slot,
                held: Macro::new(name!("Lift")),
            },
            Turn::Bind { slot, binding },
            Turn::Turn { slot, value: 0.5 },
        ];
        project.edited(edits.map(Edit::Macros)).unwrap()
    }

    fn pinned(project: &Project) -> Project {
        let section = id!(SectionId(1));
        let edits = [
            Arrange::AddSection(Section::new(section, name!("Lift"), 4)),
            Arrange::AddInstance(Instance::new(id!(InstanceId(1)), section, 4)),
            Arrange::Setting {
                at: SettingsRef::Section(section),
                setting: Setting::Pin {
                    address: TRANSPOSE,
                    value: Some(12.0),
                },
            },
        ];
        project.edited(edits.map(Edit::Arrangement)).unwrap()
    }

    fn modulated(project: &Project) -> Project {
        let points = [(0, 1.0), (4, 0.625)];
        let moving = curve(ValueUnit::Normalized, ValueMode::Hold, 8, &points);
        let modulation = Modulation {
            id: id!(ModulationId(1)),
            name: name!("Rise"),
            target: TRANSPOSE.into(),
            node: n(3),
        };
        let edits = [
            node(3, moving),
            Edit::Modulations(Modulate::Add(modulation)),
        ];
        project.edited(edits).unwrap()
    }

    fn values(project: &Project, held: &[(Target, f32)], moments: [Moment; 3]) -> [Option<f32>; 3] {
        let grooves = GrooveBank::empty();
        let mut walk = Walk::holding(project.parts(), &grooves, held);
        moments.map(|moment| walk.value(TRANSPOSE, moment))
    }

    const MOMENTS: [Moment; 3] = [Moment::Still, Moment::Step(0), Moment::Step(4)];

    #[test]
    fn a_hand_wins_over_a_modulation_over_a_pin_over_a_macro_over_what_is_written() {
        let written = base();
        assert_eq!(values(&written, &[], MOMENTS), [Some(0.0); 3]);
        // The macro, half turned, has the dial three quarters along.
        let turned = turned(&written);
        assert_eq!(values(&turned, &[], MOMENTS), [Some(48.0); 3]);
        // The section holds it over the song steps an instance lies on.
        let pinned = pinned(&turned);
        assert_eq!(
            values(&pinned, &[], MOMENTS),
            [Some(48.0), Some(48.0), Some(12.0)]
        );
        // The curve is read at the song step, and at no step of the song it is not read.
        let modulated = modulated(&pinned);
        assert_eq!(
            values(&modulated, &[], MOMENTS),
            [Some(48.0), Some(96.0), Some(24.0)]
        );
        let held = [(TRANSPOSE.into(), 0.25), (TRANSPOSE.into(), 0.5)];
        assert_eq!(values(&modulated, &held, MOMENTS), [Some(0.0); 3]);
    }

    #[test]
    fn a_moment_between_steps_reads_a_modulation_there_and_a_pin_at_its_step() {
        let project = modulated(&pinned(&base()));
        let between = [Moment::Time(3.5), Moment::Time(4.5), Moment::Time(-1.0)];
        assert_eq!(
            values(&project, &[], between),
            [Some(96.0), Some(24.0), Some(0.0)]
        );
    }

    #[test]
    fn a_stage_reads_its_setting_where_the_song_has_it() {
        let project = modulated(&base());
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let mut sounded = |step: u64| {
            let seat = walk.song_seat(step);
            let notes = walk.notes(n(2), step as i64, &seat).unwrap();
            notes[0].sounded().lead().pitch.get()
        };
        // An octave is seven degrees: 96 semitones up from middle C is past the top, and
        // 24 up is two octaves.
        assert_eq!((sounded(0), sounded(4)), (127, 84));
    }

    #[test]
    fn a_modulation_scales_a_strip_gain_and_leaves_the_fader_where_it_is() {
        let gain = Address::Mixer(MixerParam::Strip {
            strip: StripRef::Master,
            param: StripParam::Gain,
        });
        let half = curve(ValueUnit::Normalized, ValueMode::Hold, 4, &[(0, 0.5)]);
        let modulation = Modulation {
            id: id!(ModulationId(1)),
            name: name!("Duck"),
            target: gain.into(),
            node: n(1),
        };
        let project = song([(1, half)]);
        let written = project.parts().written(gain).unwrap();
        let project = project
            .edited([Edit::Modulations(Modulate::Add(modulation))])
            .unwrap();
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        assert_eq!(walk.value(gain, Moment::Step(0)), Some(written * 0.5));
        assert_eq!(walk.value(gain, Moment::Still), Some(written));
        let fader = walk.position(gain, Moment::Step(0), Gain::Fader);
        assert_eq!(fader, Some(StripParam::Gain.spec().normalize(written)));
        let heard = walk.position(gain, Moment::Step(0), Gain::Heard);
        assert_eq!(
            heard,
            Some(StripParam::Gain.spec().normalize(written * 0.5))
        );
    }
}
