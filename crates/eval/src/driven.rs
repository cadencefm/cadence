//! What a parameter is at a moment of the song.
//!
//! Four things can hold a parameter away from what is written for it, and the nearest
//! to the player wins: a hand on it, a modulation moving it, a section or an instance
//! pinning it, and a macro turning it. That order is stated here once, and everything
//! that needs a parameter's value while the song plays asks here.

use crate::walk::{within, Unread, Walk};
use cadence_model::address::{Address, Target};
use cadence_notation::spec::Spec;
use cadence_playback::moving::Ramp;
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
pub(crate) enum Moved {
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
    /// Where along its dial a hand holds a target, as the hand has it: its dial holds
    /// it there where it is read as a value, and a score where it is played.
    fn hand(&self, target: Target) -> Option<f32> {
        let mut said = self.held.iter().rev().filter(|(held, _)| *held == target);
        said.next().map(|&(_, along)| along)
    }

    /// Where a modulation has a target at a moment.
    fn modulated(
        &mut self,
        target: Target,
        moment: Moment,
        depth: usize,
    ) -> Result<Option<f32>, Unread> {
        let (Some(time), Some(step)) = (moment.time(), moment.step()) else {
            return Ok(None);
        };
        let Some(modulation) = self.parts.modulations.moving(target) else {
            return Ok(None);
        };
        let seat = self.song_seat(step);
        // A modulation reads a curve of positions, which holds nothing else.
        let along: f32 = self.read(modulation.node, time, &seat, depth + 1)?;
        Ok(Some(along))
    }

    /// The value the section or instance a moment falls in pins a parameter at.
    fn pinned(&mut self, target: Target, moment: Moment) -> Option<f32> {
        let Target::Param(address) = target else {
            return None;
        };
        self.scope_at(moment.step()?).pinned(address)
    }

    /// Where the macro that turns a target has it at a moment.
    fn turned(
        &mut self,
        target: Target,
        moment: Moment,
        depth: usize,
    ) -> Result<Option<f32>, Unread> {
        let Some(slot) = self.parts.macros.turning(target) else {
            return Ok(None);
        };
        let Some(held) = self.parts.macros.get(slot) else {
            return Ok(None);
        };
        let Some(binding) = held.binding(target) else {
            return Ok(None);
        };
        let dial = Target::Param(Address::Macro(slot));
        let turned = match self.moved(dial, moment, Gain::Heard, depth + 1)? {
            Some(Moved::Position(along) | Moved::Value(along)) => along,
            None => held.value(),
        };
        Ok(Some(binding.at(turned)))
    }

    /// What holds a target away from what is written for it at a moment: nothing when
    /// only what is written does. A target asked for again while its own place is
    /// being worked out is refused: what moves it reads it.
    pub(crate) fn moved(
        &mut self,
        target: Target,
        moment: Moment,
        gain: Gain,
        depth: usize,
    ) -> Result<Option<Moved>, Unread> {
        self.working_out(target, depth, |walk| {
            if let Some(strip) = walk.scaled(target) {
                return walk.strip_gain(strip, target, moment, gain, depth);
            }
            if let Some(along) = walk.steered(target, moment, depth)? {
                return Ok(Some(Moved::Position(along)));
            }
            if let Some(value) = walk.pinned(target, moment) {
                return Ok(Some(Moved::Value(value)));
            }
            Ok(walk.turned(target, moment, depth)?.map(Moved::Position))
        })
    }

    /// Works out where something has a target, refusing a target asked for again
    /// before its place is known.
    fn working_out<T>(
        &mut self,
        target: Target,
        depth: usize,
        work: impl FnOnce(&mut Self) -> Result<T, Unread>,
    ) -> Result<T, Unread> {
        self.budgeted(|walk| {
            walk.reached(depth);
            within(depth)?;
            if walk.moving.contains(&target) {
                return Err(Unread::Circular(target));
            }
            walk.moving.push(target);
            let worked = work(walk);
            walk.moving.pop();
            worked
        })
    }

    /// The strip a target is the gain of, where a modulation moves that gain. Such a
    /// strip keeps its fader where it is, and what moves its gain scales what the fader
    /// lets through.
    pub(crate) fn scaled(&self, target: Target) -> Option<StripRef> {
        let moved = self.parts.modulations.moving(target).is_some();
        strip_gain(target).filter(|_| moved)
    }

    /// Where along its dial a hand, or else a modulation, has a target at a moment. Of
    /// a strip's gain a modulation moves, it is how much of what the fader lets through
    /// is heard.
    fn steered(
        &mut self,
        target: Target,
        moment: Moment,
        depth: usize,
    ) -> Result<Option<f32>, Unread> {
        match self.hand(target) {
            Some(along) => Ok(Some(along)),
            None => self.modulated(target, moment, depth),
        }
    }

    /// How much of what a strip's fader lets through is heard at a moment: all of it
    /// where no modulation moves the strip's gain, and where one does, what a hand or
    /// the modulation leaves of it. A hand on a gain no modulation moves holds the
    /// fader, and leaves all of what it lets through.
    pub(crate) fn gain_scale(&mut self, strip: StripRef, moment: Moment) -> Result<f32, Unread> {
        let gain = MixerParam::Strip {
            strip,
            param: StripParam::Gain,
        };
        let target = Target::Param(gain.into());
        if self.scaled(target).is_none() {
            return Ok(1.0);
        }
        let scale = self.working_out(target, 0, |walk| walk.steered(target, moment, 0))?;
        Ok(scale.unwrap_or(1.0))
    }

    /// Whether a target can be somewhere at one step of the song and elsewhere at
    /// another: a hand holds it, a modulation moves it, a section or an instance pins
    /// it, or the macro that turns it is itself moved so. For the fader of a strip whose
    /// gain a modulation moves, the hand and the modulation do not count: they scale
    /// what the fader lets through.
    pub(crate) fn moves(&self, target: Target, gain: Gain) -> bool {
        let turning = self.parts.macros.turning(target);
        self.held_away(target, gain)
            || turning.is_some_and(|slot| {
                // No macro turns another's dial: a binding never targets a macro.
                let dial = Target::Param(Address::Macro(slot));
                self.held_away(dial, Gain::Heard)
            })
    }

    /// Whether a hand, a modulation, a section or an instance holds a target away from
    /// what is written for it, as [`Walk::moves`] counts them.
    fn held_away(&self, target: Target, gain: Gain) -> bool {
        let modulated = self.parts.modulations.moving(target).is_some();
        let scaled = gain == Gain::Fader && self.scaled(target).is_some();
        if !scaled && (modulated || self.hand(target).is_some()) {
            return true;
        }
        let mut settings = self.parts.arrangement.settings();
        match target {
            Target::Param(address) => settings.any(|(_, set)| set.pins.get(address).is_some()),
            Target::Marker { .. } => false,
        }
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
    ) -> Result<Option<Moved>, Unread> {
        let pinned = self.pinned(target, moment).map(Moved::Value);
        let fader = match pinned {
            Some(pinned) => Some(pinned),
            None => self.turned(target, moment, depth)?.map(Moved::Position),
        };
        if gain == Gain::Fader {
            return Ok(fader);
        }
        // A share of what the fader lets through, as a score holds a position.
        let scale = self.steered(target, moment, depth)?.map(Ramp::kept);
        if scale.is_none() && fader.is_none() {
            return Ok(None);
        }
        let spec = StripParam::Gain.spec();
        let fader = match fader {
            Some(Moved::Value(gain)) => gain,
            Some(Moved::Position(along)) => spec.denormalize(along),
            None => match self.parts.mixer.strip(strip) {
                Some(strip) => strip.gain(),
                None => return Ok(None),
            },
        };
        Ok(Some(Moved::Value(fader * scale.unwrap_or(1.0))))
    }

    /// The value of a parameter at a moment, in its own measure: where something holds
    /// it, or what is written. Nothing when it is unset and nothing holds it, and
    /// nothing when it is not there.
    pub fn value(&mut self, address: Address, moment: Moment) -> Result<Option<f32>, Unread> {
        self.value_in(address, moment, 0)
    }

    /// The value of a parameter at a moment, asked for `depth` readings in.
    pub(crate) fn value_in(
        &mut self,
        address: Address,
        moment: Moment,
        depth: usize,
    ) -> Result<Option<f32>, Unread> {
        let driven = self.driven_in(address, moment, depth)?;
        Ok(driven.or_else(|| self.parts.written(address)))
    }

    /// The value something holds a parameter at at a moment, in its own measure:
    /// nothing when only what is written says what it is.
    pub(crate) fn driven(
        &mut self,
        address: Address,
        moment: Moment,
    ) -> Result<Option<f32>, Unread> {
        self.driven_in(address, moment, 0)
    }

    fn driven_in(
        &mut self,
        address: Address,
        moment: Moment,
        depth: usize,
    ) -> Result<Option<f32>, Unread> {
        Ok(
            match self.moved(Target::Param(address), moment, Gain::Heard, depth)? {
                Some(Moved::Value(value)) => Some(value),
                Some(Moved::Position(along)) => {
                    let spec = self.parts.spec(address, self.grooves);
                    spec.map(|spec| spec.denormalize(along))
                }
                None => None,
            },
        )
    }

    /// Where along its dial a parameter is at a moment: where something holds it, or
    /// where what is written puts it, and an unset one where it rests. Nothing for a
    /// parameter that is not there.
    pub fn position(
        &mut self,
        address: Address,
        moment: Moment,
        gain: Gain,
    ) -> Result<Option<f32>, Unread> {
        match self.parts.spec(address, self.grooves) {
            Some(spec) => self.along(address, &spec, moment, gain).map(Some),
            None => Ok(None),
        }
    }

    /// Where along its dial, as `spec` has it, a parameter is at a moment.
    pub(crate) fn along(
        &mut self,
        address: Address,
        spec: &Spec<'_>,
        moment: Moment,
        gain: Gain,
    ) -> Result<f32, Unread> {
        let along = match self.moved(Target::Param(address), moment, gain, 0)? {
            Some(Moved::Position(along)) => along,
            Some(Moved::Value(value)) => spec.normalize(value),
            None => spec.normalize(self.parts.written(address).unwrap_or(spec.default())),
        };
        Ok(along)
    }

    /// Where a marker of a sampler is at a moment. A marker is measured against a
    /// sample the project only names, so what holds it is left along its dial for
    /// whoever has the sample.
    pub(crate) fn marker(&mut self, target: Target, moment: Moment) -> Result<FrameValue, Unread> {
        // Nothing pins a marker: a section and an instance pin parameters.
        let along =
            self.working_out(target, 0, |walk| match walk.steered(target, moment, 0)? {
                Some(along) => Ok(Some(along)),
                None => walk.turned(target, moment, 0),
            })?;
        Ok(along.map_or(FrameValue::Written, FrameValue::Normalized))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{
        band, curve, degree, heard, item, item_id, n, node, notes, song, stage, RACK,
    };
    use cadence_id::id;
    use cadence_model::arrangement::context::VoiceParam;
    use cadence_model::arrangement::item::Play;
    use cadence_model::arrangement::param::ContextParam;
    use cadence_model::arrangement::section::Setting;
    use cadence_model::macros::{Binding, Edit as Turn, Macro, MacroSlot};
    use cadence_model::material::kind::ValueUnit;
    use cadence_model::material::nodes::{Mistyped, MAX_DEPTH};
    use cadence_model::material::transform::{NodeParam, Transform};
    use cadence_model::modulation::{Edit as Modulate, Modulation};
    use cadence_model::project::{Edit, Project};
    use cadence_music::curve::ValueMode;
    use cadence_music::note::{Note, Tone, Velocity};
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
        let pin = Setting::Pin {
            address: TRANSPOSE,
            value: Some(12.0),
        };
        let edits = [
            crate::fixture::section(1, 4),
            crate::fixture::instance(1, 1, 4),
            crate::fixture::in_section(1, pin),
        ];
        project.edited(edits).unwrap()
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
        moments.map(|moment| walk.value(TRANSPOSE, moment).unwrap())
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
    fn a_setting_is_worked_out_as_deep_as_the_deepest_a_chain_may_be_and_no_deeper() {
        let grooves = GrooveBank::empty();
        let value = |project: &Project, depth| {
            let mut walk = Walk::new(project.parts(), &grooves);
            walk.value_in(TRANSPOSE, Moment::Step(0), depth)
        };
        let too_deep = Err(Unread::Mistyped(Mistyped::TooDeep));
        let written = base();
        assert_eq!(value(&written, MAX_DEPTH - 1), Ok(Some(0.0)));
        assert_eq!(value(&written, MAX_DEPTH), too_deep);
        // The dial of the macro that turns it is worked out one deeper.
        let turned = turned(&written);
        assert_eq!(value(&turned, MAX_DEPTH - 2), Ok(Some(48.0)));
        assert_eq!(value(&turned, MAX_DEPTH - 1), too_deep);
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
    fn a_hand_between_or_past_the_ends_of_a_dial_reads_as_the_dial_holds_it() {
        let written = base();
        let at = |along: f32| values(&written, &[(TRANSPOSE.into(), along)], MOMENTS);
        // Half a semitone and more up is a semitone; past either end is the end.
        assert_eq!(at(0.503), [Some(1.0); 3]);
        assert_eq!(at(1.5), [Some(96.0); 3]);
        assert_eq!(at(-0.5), [Some(-96.0); 3]);
    }

    #[test]
    fn a_part_nothing_writes_is_along_its_dial_where_it_rests() {
        let dynamics: Address = ContextParam::Lane {
            lane: crate::fixture::LANE,
            param: VoiceParam::Dynamics,
        }
        .into();
        let project = band([(1, notes(1, &[(0, degree(1))]))]);
        assert_eq!(project.parts().written(dynamics), None);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        // Dynamics go from nothing to twice as hard, and rest at as hard as written:
        // halfway along.
        assert_eq!(
            walk.position(dynamics, Moment::Step(0), Gain::Heard),
            Ok(Some(0.5))
        );
    }

    #[test]
    fn a_setting_a_hand_moves_between_whole_values_is_played_whole() {
        use cadence_model::material::transform::ArpMode;
        let setting = |node, param| {
            Target::Param(Address::Node {
                node: n(node),
                param,
            })
        };
        let arp = Transform::Arp {
            mode: ArpMode::Up,
            rate: 1,
        };
        let values = Transform::NotesFromValues {
            degree_offset: 0,
            velocity: Velocity::DEFAULT,
            gate: cadence_music::note::NoteGate::DEFAULT,
        };
        let nodes = [
            (1, notes(4, &[(0, degree(1))])),
            (2, stage(Transform::Transpose { semitones: 0 }, 1, &[])),
            (3, stage(Transform::Shift { steps: 0 }, 1, &[])),
            (4, stage(arp, 1, &[])),
            (
                5,
                curve(ValueUnit::Degrees, ValueMode::Hold, 4, &[(0, 0.0)]),
            ),
            (6, stage(values, 5, &[1])),
        ];
        let project = song(nodes);
        // Each a little past the middle of a whole value and the next.
        let held = [
            (setting(2, NodeParam::Transpose), 0.503),
            (setting(3, NodeParam::ShiftSteps), 0.505),
            (setting(4, NodeParam::ArpRate), 0.55),
            (setting(6, NodeParam::DegreeOffset), 0.505),
        ];
        let grooves = GrooveBank::empty();
        let mut walk = Walk::holding(project.parts(), &grooves, &held);
        let seat = walk.alone();
        let mut pitches = |node, step| {
            let notes = walk.notes(n(node), step, &seat).unwrap();
            let pitches = notes.iter().map(|note| note.sounded().lead().pitch.get());
            pitches.collect::<Vec<_>>()
        };
        // A semitone up, a step later, three a step, and a degree up.
        assert_eq!(pitches(2, 0), [61]);
        assert_eq!((pitches(3, 0), pitches(3, 1)), (vec![], vec![60]));
        assert_eq!(pitches(4, 0), [60, 60, 60]);
        assert_eq!(pitches(6, 0), [62]);
    }

    #[test]
    fn a_hand_past_the_end_of_a_strip_gain_a_modulation_moves_lets_all_the_fader_through() {
        let gain = Address::Mixer(MixerParam::Strip {
            strip: StripRef::Rack(RACK),
            param: StripParam::Gain,
        });
        let half = curve(ValueUnit::Normalized, ValueMode::Hold, 4, &[(0, 0.5)]);
        let modulation = Modulation {
            id: id!(ModulationId(1)),
            name: name!("Duck"),
            target: gain.into(),
            node: n(1),
        };
        let edits = [
            Edit::set(gain, 0.5),
            Edit::Modulations(Modulate::Add(modulation)),
        ];
        let project = band([(1, half)]).edited(edits).unwrap();
        let grooves = GrooveBank::empty();
        let held = [(gain.into(), 1.5)];
        let mut walk = Walk::holding(project.parts(), &grooves, &held);
        assert_eq!(walk.value(gain, Moment::Step(0)), Ok(Some(0.5)));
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
        assert_eq!(
            walk.value(gain, Moment::Step(0)).unwrap(),
            Some(written * 0.5)
        );
        assert_eq!(walk.value(gain, Moment::Still).unwrap(), Some(written));
        let fader = walk.position(gain, Moment::Step(0), Gain::Fader).unwrap();
        assert_eq!(fader, Some(StripParam::Gain.spec().normalize(written)));
        let heard = walk.position(gain, Moment::Step(0), Gain::Heard).unwrap();
        assert_eq!(
            heard,
            Some(StripParam::Gain.spec().normalize(written * 0.5))
        );
    }

    #[test]
    fn a_hand_on_a_strip_gain_a_modulation_moves_scales_the_fader_in_the_modulations_place() {
        let gain = Address::Mixer(MixerParam::Strip {
            strip: StripRef::Rack(RACK),
            param: StripParam::Gain,
        });
        // All of the fader until step 8, and a quarter of it from there.
        let points = [(0, 1.0), (8, 0.25)];
        let shape = curve(ValueUnit::Normalized, ValueMode::Hold, 16, &points);
        let modulation = Modulation {
            id: id!(ModulationId(1)),
            name: name!("Shape"),
            target: gain.into(),
            node: n(1),
        };
        let edits = [
            Edit::set(gain, 0.5),
            Edit::Modulations(Modulate::Add(modulation)),
        ];
        let project = band([(1, shape)]).edited(edits).unwrap();
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let steps = [Moment::Step(0), Moment::Step(8)];
        assert_eq!(
            steps.map(|step| walk.value(gain, step).unwrap()),
            [Some(0.5), Some(0.125)]
        );

        // Eight tenths of what the fader lets through, whatever the curve is at. Were
        // the hand in the fader's place, the curve would still scale it, and step 8
        // would be a quarter of step 0.
        let held = [(gain.into(), 0.8)];
        let mut walk = Walk::holding(project.parts(), &grooves, &held);
        assert_eq!(
            steps.map(|step| walk.value(gain, step).unwrap()),
            [Some(0.4), Some(0.4)]
        );
        let along = |value| Some(StripParam::Gain.spec().normalize(value));
        let fader = walk.position(gain, Moment::Step(8), Gain::Fader).unwrap();
        let heard = walk.position(gain, Moment::Step(8), Gain::Heard).unwrap();
        assert_eq!((fader, heard), (along(0.5), along(0.4)));
    }

    #[test]
    fn a_macro_turns_the_dynamics_of_an_item() {
        let dynamics: Address = ContextParam::Item {
            item: item_id(1),
            param: VoiceParam::Dynamics,
        }
        .into();
        let soft = Note::new(Tone {
            velocity: Velocity::new(0.25).unwrap(),
            ..degree(1).tones.lead()
        });
        let edits = [item(1, Play::of(n(1)), 0, 4), Edit::set(dynamics, 0.5)];
        let written = band([(1, notes(1, &[(0, soft)]))]).edited(edits).unwrap();
        // The macro is turned all the way, and the dial of a dynamic ends at twice as
        // hard.
        let slot = MacroSlot::new(1).unwrap();
        let turned = [
            Turn::Add {
                slot,
                held: Macro::new(name!("Push")),
            },
            Turn::Bind {
                slot,
                binding: Binding::new(dynamics.into(), 0.0, 1.0).unwrap(),
            },
            Turn::Turn { slot, value: 1.0 },
        ];
        let turned = written.edited(turned.map(Edit::Macros)).unwrap();
        let read = |project: &Project| {
            let grooves = GrooveBank::empty();
            let mut walk = Walk::new(project.parts(), &grooves);
            let value = walk.value(dynamics, Moment::Step(0)).unwrap();
            let played = heard(&mut walk, 0);
            (value, played[0].tones.lead().velocity.as_f32())
        };
        assert_eq!(read(&written), (Some(0.5), 0.125));
        assert_eq!(read(&turned), (Some(2.0), 0.5));
    }

    #[test]
    fn a_hand_on_the_steps_of_a_shift_shifts_the_curve_a_modulation_reads() {
        let pan = Address::Mixer(MixerParam::Strip {
            strip: StripRef::Rack(RACK),
            param: StripParam::Pan,
        });
        let steps = Address::Node {
            node: n(2),
            param: NodeParam::ShiftSteps,
        };
        let points = [(0, 0.2), (4, 0.9)];
        let nodes = [
            (1, curve(ValueUnit::Normalized, ValueMode::Hold, 8, &points)),
            (2, stage(Transform::Shift { steps: 0 }, 1, &[])),
        ];
        let modulation = Modulation {
            id: id!(ModulationId(1)),
            name: name!("Sway"),
            target: pan.into(),
            node: n(2),
        };
        let project = band(nodes)
            .edited([Edit::Modulations(Modulate::Add(modulation))])
            .unwrap();
        let at_step_four = |held: &[(Target, f32)]| {
            let grooves = GrooveBank::empty();
            let mut walk = Walk::holding(project.parts(), &grooves, held);
            walk.position(pan, Moment::Step(4), Gain::Heard).unwrap()
        };
        assert_eq!(at_step_four(&[]), Some(0.9));
        // Four steps on, the curve is at step 4 where it was at its first step.
        let four_on = NodeParam::ShiftSteps.spec().normalize(4.0);
        assert_eq!(at_step_four(&[(steps.into(), four_on)]), Some(0.2));
    }
}
