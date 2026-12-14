//! What the conductor has the tempo and the feel at as the song goes by.
//!
//! An instance sets over its section, and its section over the song. At each of the
//! three something may hold a setting away from what is written there, and the nearest
//! to set it or to hold it has the say.

use crate::driven::Moment;
use crate::walk::Walk;
use cadence_model::address::Address;
use cadence_model::arrangement::context::{ConductorContext, ConductorParam};
use cadence_model::arrangement::param::ContextParam;
use cadence_model::arrangement::section::SettingsRef;
use cadence_model::scope::Scope;
use cadence_music::tempo::Bpm;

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
    pub fn tempo(&mut self, song_step: u64) -> Bpm {
        let moment = Moment::Step(song_step);
        let held = |bpm: f32| Bpm::clamped(f64::from(bpm));
        for (at, set) in levels(&self.parts.scope_at(song_step)) {
            let driven = self.driven(set_at(at, ConductorParam::Tempo), moment);
            if let Some(tempo) = driven.map(held).or(set.tempo()) {
                return tempo;
            }
        }
        let driven = self.driven(Address::Song(ConductorParam::Tempo), moment);
        driven.map_or(self.parts.song.tempo, held)
    }

    /// How late the conductor has every second step played where a scope holds, as a
    /// share of a step: on time when nothing sets a feel.
    pub(crate) fn conducted_feel(&mut self, scope: &Scope<'a>, moment: Moment) -> f32 {
        for (at, _) in levels(scope) {
            if let Some(feel) = self.value(set_at(at, ConductorParam::Feel), moment) {
                return feel;
            }
        }
        let song = self.value(Address::Song(ConductorParam::Feel), moment);
        song.unwrap_or(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{curve, node, song};
    use cadence_id::id;
    use cadence_model::arrangement::section::{Instance, Section};
    use cadence_model::arrangement::Edit as Arrange;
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
        [0, 4].map(|step| walk.tempo(step).as_f64())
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
                let feel = walk.conducted_feel(&scope, Moment::Step(step));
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
}
