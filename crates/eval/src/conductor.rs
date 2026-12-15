//! What the conductor has the tempo and the feel at as the song goes by.
//!
//! An instance sets over its section, and its section over the song. At each of the
//! three something may hold a setting away from what is written there, and the nearest
//! to set it or to hold it has the say.

use crate::driven::Moment;
use crate::walk::{Unread, Walk};
use cadence_dsp::tempo::Bpm;
use cadence_model::address::Address;
use cadence_model::arrangement::context::{ConductorContext, ConductorParam};
use cadence_model::arrangement::param::ContextParam;
use cadence_model::arrangement::section::SettingsRef;
use cadence_model::scope::Scope;

/// Where a scope reads a conductor setting above the song, nearest first: its
/// instance, then the instance's section.
fn levels<'a>(scope: &Scope<'a>) -> impl Iterator<Item = (SettingsRef, &'a ConductorContext)> {
    let levels = scope.within().map(|placed| {
        let own = SettingsRef::Instance(placed.instance.id);
        let shared = SettingsRef::Section(placed.section.id);
        let own = (own, &placed.instance.settings.conductor);
        [own, (shared, &placed.section.settings.conductor)]
    });
    levels.into_iter().flatten()
}

fn set_at(at: SettingsRef, param: ConductorParam) -> Address {
    ContextParam::Conductor { at, param }.into()
}

impl<'a> Walk<'a> {
    /// The tempo at a song step. It goes by where the step is in the song, whatever
    /// plays there.
    pub fn tempo(&mut self, song_step: u64) -> Result<Bpm, Unread> {
        let moment = Moment::Step(song_step);
        let held = |bpm: f32| Bpm::clamped(f64::from(bpm));
        for (at, set) in levels(&self.parts.scope_at(song_step)) {
            let driven = self.driven(set_at(at, ConductorParam::Tempo), moment)?;
            if let Some(tempo) = driven.map(held).or(set.tempo()) {
                return Ok(tempo);
            }
        }
        let driven = self.driven(Address::Song(ConductorParam::Tempo), moment)?;
        Ok(driven.map_or(self.parts.song.tempo, held))
    }

    /// How late the conductor has every second step played where a scope holds, as a
    /// share of a step: on time when nothing sets a feel.
    pub(crate) fn conducted_feel(
        &mut self,
        scope: &Scope<'a>,
        moment: Moment,
    ) -> Result<f32, Unread> {
        for (at, _) in levels(scope) {
            if let Some(feel) = self.value(set_at(at, ConductorParam::Feel), moment)? {
                return Ok(feel);
            }
        }
        let song = self.value(Address::Song(ConductorParam::Feel), moment)?;
        Ok(song.unwrap_or(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{curve, instance, instance_id, node, section, section_id, song};
    use cadence_id::id;
    use cadence_model::address::Target;
    use cadence_model::arrangement::section::{Instance, Section};
    use cadence_model::arrangement::Edit as Arrange;
    use cadence_model::macros::{Binding, Edit as Turn, Macro, MacroSlot};
    use cadence_model::material::kind::ValueUnit;
    use cadence_model::modulation::{Edit as Modulate, Modulation};
    use cadence_model::project::{Edit, Project};
    use cadence_music::curve::ValueMode;
    use cadence_notation::name;
    use cadence_sound::filter_grooves::GrooveBank;

    const SECTION: SettingsRef = SettingsRef::Section(id!(SectionId(1)));
    const INSTANCE: SettingsRef = SettingsRef::Instance(id!(InstanceId(1)));

    /// A song at 120 with a section of four steps placed from its fifth step.
    fn sectioned() -> Project {
        let section = id!(SectionId(1));
        let edits = [
            Edit::set(Address::Song(ConductorParam::Tempo), 120.0),
            Arrange::AddSection(Section::new(section, name!("Lift"), 4)).into(),
            Arrange::AddInstance(Instance::new(id!(InstanceId(1)), section, 4)).into(),
        ];
        song([]).edited(edits).unwrap()
    }

    fn tempos(project: &Project) -> [f64; 2] {
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        [0, 4].map(|step| walk.tempo(step).unwrap().as_f64())
    }

    #[test]
    fn the_nearest_to_set_a_tempo_has_the_say() {
        let song = sectioned();
        let shared = Edit::set(set_at(SECTION, ConductorParam::Tempo), 90.0);
        let shared = song.edited([shared]).unwrap();
        let own = Edit::set(set_at(INSTANCE, ConductorParam::Tempo), 100.0);
        let own = shared.edited([own]).unwrap();
        assert_eq!(tempos(&song), [120.0, 120.0]);
        assert_eq!(tempos(&shared), [120.0, 90.0]);
        assert_eq!(tempos(&own), [120.0, 100.0]);
    }

    #[test]
    fn what_moves_a_sections_tempo_leaves_a_tempo_its_instance_sets() {
        let halfway = curve(ValueUnit::Normalized, ValueMode::Hold, 4, &[(0, 0.5)]);
        let moving = Modulation {
            id: id!(ModulationId(1)),
            name: name!("Drift"),
            target: set_at(SECTION, ConductorParam::Tempo).into(),
            node: id!(NodeId(1)),
        };
        let moved = [node(1, halfway), Edit::Modulations(Modulate::Add(moving))];
        let moved = sectioned().edited(moved).unwrap();
        let halfway = f64::from(ConductorParam::Tempo.spec().denormalize(0.5));
        assert_eq!(tempos(&moved), [120.0, halfway]);

        let own = Edit::set(set_at(INSTANCE, ConductorParam::Tempo), 100.0);
        let own = moved.edited([own]).unwrap();
        assert_eq!(tempos(&own), [120.0, 100.0]);
    }

    #[test]
    fn a_feel_is_conducted_by_the_nearest_to_set_one_and_is_none_when_none_does() {
        let feel = |project: &Project| {
            let grooves = GrooveBank::empty();
            let mut walk = Walk::new(project.parts(), &grooves);
            [0, 4].map(|step| {
                let scope = walk.parts.scope_at(step);
                let feel = walk.conducted_feel(&scope, Moment::Step(step)).unwrap();
                (feel * 100.0).round() as i32
            })
        };
        let song = sectioned();
        let whole = Edit::set(Address::Song(ConductorParam::Feel), 0.1);
        let whole = song.edited([whole]).unwrap();
        let shared = Edit::set(set_at(SECTION, ConductorParam::Feel), 0.2);
        let shared = whole.edited([shared]).unwrap();
        assert_eq!(feel(&song), [0, 0]);
        assert_eq!(feel(&whole), [10, 10]);
        assert_eq!(feel(&shared), [10, 20]);
    }

    const SONG_TEMPO: Address = Address::Song(ConductorParam::Tempo);
    const SONG_FEEL: Address = Address::Song(ConductorParam::Feel);

    /// Where along its dial a conductor setting is at a value.
    fn along(param: ConductorParam, value: f32) -> f32 {
        param.spec().normalize(value)
    }

    /// A song at 120 with a feel of 0.18, and a section over each of its first three
    /// bars: a verse that sets nothing, a chorus at 128 played straight, and the
    /// chorus again, where that instance sets 134 and a feel of 0.08. The fourth bar
    /// is the song's alone.
    fn three_bars_of_sections() -> Project {
        let chorus = SettingsRef::Section(section_id(2));
        let again = SettingsRef::Instance(instance_id(3));
        let (tempo, feel) = (ConductorParam::Tempo, ConductorParam::Feel);
        let edits = [
            Edit::set(SONG_TEMPO, 120.0),
            Edit::set(SONG_FEEL, 0.18),
            section(1, 16),
            instance(1, 1, 0),
            section(2, 16),
            instance(2, 2, 16),
            instance(3, 2, 32),
            Edit::set(set_at(chorus, tempo), 128.0),
            Edit::set(set_at(chorus, feel), 0.0),
            Edit::set(set_at(again, tempo), 134.0),
            Edit::set(set_at(again, feel), 0.08),
        ];
        song([]).edited(edits).unwrap()
    }

    /// The same with a macro turned all the way, which has the song's tempo at 140
    /// and its feel at 0.3.
    fn turned(project: &Project) -> Project {
        let slot = MacroSlot::new(1).unwrap();
        let (tempo, feel) = (ConductorParam::Tempo, ConductorParam::Feel);
        let faster = Binding::new(SONG_TEMPO.into(), along(tempo, 110.0), along(tempo, 140.0));
        let later = Binding::new(SONG_FEEL.into(), 0.0, along(feel, 0.3));
        let edits = [
            Turn::Add {
                slot,
                held: Macro::new(name!("Drive")),
            },
            Turn::Bind {
                slot,
                binding: faster.unwrap(),
            },
            Turn::Bind {
                slot,
                binding: later.unwrap(),
            },
            Turn::Turn { slot, value: 1.0 },
        ];
        project.edited(edits.map(Edit::Macros)).unwrap()
    }

    /// The same with a modulation that has the song's tempo at 100.
    fn modulated(project: &Project) -> Project {
        let slower = along(ConductorParam::Tempo, 100.0);
        let slower = curve(ValueUnit::Normalized, ValueMode::Hold, 16, &[(0, slower)]);
        let moving = Modulation {
            id: id!(ModulationId(1)),
            name: name!("Drag"),
            target: SONG_TEMPO.into(),
            node: id!(NodeId(1)),
        };
        let edits = [node(1, slower), Edit::Modulations(Modulate::Add(moving))];
        project.edited(edits).unwrap()
    }

    /// The tempo, to a tenth of a beat a minute, and the conductor's feel, in
    /// thousandths of a step, at the first step of each of the song's first four
    /// bars.
    fn by_bar(project: &Project, held: &[(Target, f32)]) -> ([f64; 4], [i32; 4]) {
        let grooves = GrooveBank::empty();
        let mut walk = Walk::holding(project.parts(), &grooves, held);
        let bars = [0, 16, 32, 48];
        let tempos = bars.map(|step| (walk.tempo(step).unwrap().as_f64() * 10.0).round() / 10.0);
        let feels = bars.map(|step| {
            let scope = walk.parts.scope_at(step);
            let feel = walk.conducted_feel(&scope, Moment::Step(step)).unwrap();
            (feel * 1000.0).round() as i32
        });
        (tempos, feels)
    }

    #[test]
    fn a_macro_on_the_songs_tempo_and_feel_is_heard_where_no_section_sets_one() {
        let written = three_bars_of_sections();
        let (tempos, feels) = by_bar(&written, &[]);
        assert_eq!(tempos, [120.0, 128.0, 134.0, 120.0]);
        assert_eq!(feels, [180, 0, 80, 180]);
        // The verse sets nothing and takes what the macro has the song at. The chorus
        // keeps what is written for it, and its second instance what that sets.
        let (tempos, feels) = by_bar(&turned(&written), &[]);
        assert_eq!(tempos, [140.0, 128.0, 134.0, 140.0]);
        assert_eq!(feels, [300, 0, 80, 300]);
    }

    #[test]
    fn a_modulation_of_the_songs_tempo_is_heard_where_no_section_sets_one() {
        let moved = modulated(&turned(&three_bars_of_sections()));
        let (tempos, feels) = by_bar(&moved, &[]);
        assert_eq!(tempos, [100.0, 128.0, 134.0, 100.0]);
        assert_eq!(feels, [300, 0, 80, 300]);
    }

    #[test]
    fn a_hand_on_the_songs_tempo_and_feel_is_heard_where_no_section_sets_one() {
        let moved = modulated(&turned(&three_bars_of_sections()));
        let held = [
            (SONG_TEMPO.into(), along(ConductorParam::Tempo, 150.0)),
            (SONG_FEEL.into(), along(ConductorParam::Feel, 0.4)),
        ];
        let (tempos, feels) = by_bar(&moved, &held);
        assert_eq!(tempos, [150.0, 128.0, 134.0, 150.0]);
        assert_eq!(feels, [400, 0, 80, 400]);
    }
}
